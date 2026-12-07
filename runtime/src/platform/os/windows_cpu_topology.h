#ifndef SCOOP_WINDOWS_CPU_TOPOLOGY_H
#define SCOOP_WINDOWS_CPU_TOPOLOGY_H

#include <stdlib.h>

/* Thread CPU Sets take precedence over the process default. */
static bool intersect_cpu_sets(KAFFINITY *allowed, USHORT groups) {
    ULONG count = 0;
    HANDLE owner = GetCurrentThread();
    BOOL(WINAPI * query)(HANDLE, PULONG, ULONG, PULONG) = GetThreadSelectedCpuSets;
    if (!query(owner, NULL, 0, &count) && GetLastError() != ERROR_INSUFFICIENT_BUFFER)
        return false;
    if (!count) {
        query = GetProcessDefaultCpuSets;
        owner = GetCurrentProcess();
        if (!query(owner, NULL, 0, &count) && GetLastError() != ERROR_INSUFFICIENT_BUFFER)
            return false;
    }
    ULONG *ids = count ? calloc(count, sizeof *ids) : NULL;
    ULONG bytes = 0;
    GetSystemCpuSetInformation(NULL, 0, &bytes, GetCurrentProcess(), 0);
    SYSTEM_CPU_SET_INFORMATION *info = bytes ? malloc(bytes) : NULL;
    struct GroupSets {
        KAFFINITY available, selected;
    };
    struct GroupSets *masks = calloc(groups, sizeof *masks);
    bool ok = info && masks && (!count || (ids && query(owner, ids, count, &count))) &&
              GetSystemCpuSetInformation(info, bytes, &bytes, GetCurrentProcess(), 0);
    bool any_selected = false;
    for (ULONG offset = 0; ok && offset < bytes;) {
        SYSTEM_CPU_SET_INFORMATION *set = (void *)((char *)info + offset);
        if (!set->Size || set->Size > bytes - offset) {
            ok = false;
            break;
        }
        if (set->Type == CpuSetInformation && set->CpuSet.Group < groups &&
            (!set->CpuSet.Allocated || set->CpuSet.AllocatedToTargetProcess)) {
            USHORT g = set->CpuSet.Group;
            KAFFINITY bit = (KAFFINITY)1 << set->CpuSet.LogicalProcessorIndex;
            masks[g].available |= bit;
            for (ULONG i = 0; i < count; ++i) {
                if (ids[i] == set->CpuSet.Id) {
                    masks[g].selected |= bit;
                    any_selected |= (allowed[g] & bit) != 0;
                    break;
                }
            }
        }
        offset += set->Size;
    }
    if (ok) {
        /* Windows ignores a soft assignment that conflicts with hard affinity. */
        for (USHORT g = 0; g < groups; ++g)
            allowed[g] &= any_selected ? masks[g].selected : masks[g].available;
    }
    free(masks);
    free(info);
    free(ids);
    return ok;
}

static size_t mask_count(KAFFINITY mask) {
    size_t count = 0;
    for (; mask; mask &= mask - 1)
        ++count;
    return count;
}

static size_t windows_physical_processor_count(size_t limit) {
    USHORT groups = GetActiveProcessorGroupCount();
    USHORT assigned = groups;
    USHORT *ids = calloc(groups, sizeof *ids);
    KAFFINITY *allowed = calloc(groups, sizeof *allowed);
    GROUP_AFFINITY thread;
    DWORD_PTR process, system;
    size_t fallback = GetActiveProcessorCount(ALL_PROCESSOR_GROUPS);
    size_t cores = 0;
    bool process_known = GetProcessAffinityMask(GetCurrentProcess(), &process, &system) && process;
    if (process_known)
        fallback = mask_count(process);
    if (!GetThreadGroupAffinity(GetCurrentThread(), &thread) || !thread.Mask)
        goto done;
    KAFFINITY primary = thread.Mask;
    if (process_known)
        primary &= process;
    if (primary)
        fallback = mask_count(primary);
    if (!groups || !ids || !allowed)
        goto done;
    if (groups == 1)
        ids[0] = 0;
    else if (!GetProcessGroupAffinity(GetCurrentProcess(), &assigned, ids))
        goto done;
    /* The current-process pseudo handle reports the calling thread's primary group.
       Older Windows reports empty process masks for a multi-group process, where a
       thread can only execute in its own group. */
    bool span_groups = process_known && primary == system;
    for (USHORT i = 0; i < assigned; ++i) {
        USHORT g = ids[i];
        if (g < groups)
            allowed[g] = g == thread.Group ? primary : (span_groups ? ~(KAFFINITY)0 : 0);
    }
    bool sets_known = intersect_cpu_sets(allowed, groups);
    size_t logical = 0;
    for (USHORT g = 0; g < groups; ++g) {
        size_t bits = mask_count(allowed[g]);
        DWORD active = GetActiveProcessorCount(g);
        logical += bits < active ? bits : active;
    }
    if (logical)
        fallback = logical;
    if (!sets_known)
        goto done;

    DWORD bytes = 0;
    GetLogicalProcessorInformationEx(RelationProcessorCore, NULL, &bytes);
    SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX *info = bytes ? malloc(bytes) : NULL;
    if (info && GetLogicalProcessorInformationEx(RelationProcessorCore, info, &bytes)) {
        for (DWORD offset = 0; offset < bytes && cores < limit;) {
            SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX *record = (void *)((char *)info + offset);
            if (!record->Size || record->Size > bytes - offset) {
                cores = 0;
                break;
            }
            for (WORD i = 0; i < record->Processor.GroupCount; ++i) {
                GROUP_AFFINITY mask = record->Processor.GroupMask[i];
                if (mask.Group < groups && (allowed[mask.Group] & mask.Mask)) {
                    ++cores;
                    break;
                }
            }
            offset += record->Size;
        }
    }
    free(info);
done:
    free(ids);
    free(allowed);
    if (!cores)
        cores = fallback ? fallback : 1;
    return cores < limit ? cores : limit;
}

#endif
