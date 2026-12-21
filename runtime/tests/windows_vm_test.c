#include "platform/platform.h"
#include "platform/primitives.h"
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

extern const ScoopMappingOps scoop_windows_mapping_ops;
static const ScoopMappingOps *const vm = &scoop_windows_mapping_ops;

__attribute__((noinline)) static void grow_stack(unsigned depth) {
    volatile unsigned char storage[8192];
    storage[0] = (unsigned char)depth;
    storage[sizeof storage - 1] = 75;
    ScoopPlatformStackBounds bounds;
    ScoopPlatformError error = {0};
    assert(scoop_platform_query_stack_bounds(&bounds, &error));
    assert((uintptr_t)storage >= (uintptr_t)bounds.low);
    assert((uintptr_t)storage + sizeof storage <= (uintptr_t)bounds.high);
    if (depth != 0)
        grow_stack(depth - 1);
    assert(storage[0] == depth && storage[sizeof storage - 1] == 75);
}

static void *worker(void *argument) {
    (void)argument;
    grow_stack(16);
    return NULL;
}

static MEMORY_BASIC_INFORMATION query(void *address) {
    MEMORY_BASIC_INFORMATION info;
    assert(VirtualQuery(address, &info, sizeof info) == sizeof info);
    return info;
}

static void check_selected_cpu_sets(GROUP_AFFINITY affinity) {
    HANDLE process = GetCurrentProcess(), thread = GetCurrentThread();
    DWORD_PTR process_mask, system;
    if (GetProcessAffinityMask(process, &process_mask, &system) && process_mask)
        affinity.Mask &= process_mask;
    ULONG bytes = 0;
    GetSystemCpuSetInformation(NULL, 0, &bytes, process, 0);
    SYSTEM_CPU_SET_INFORMATION *sets = malloc(bytes);
    assert(bytes && sets && GetSystemCpuSetInformation(sets, bytes, &bytes, process, 0));
    ULONG pair[2], first_core = 0, saved_count = 0;
    bool have_first = false;
    GetThreadSelectedCpuSets(thread, NULL, 0, &saved_count);
    ULONG *saved = saved_count ? calloc(saved_count, sizeof *saved) : NULL;
    if (saved_count)
        assert(saved && GetThreadSelectedCpuSets(thread, saved, saved_count, &saved_count));
    for (ULONG offset = 0; offset < bytes;) {
        SYSTEM_CPU_SET_INFORMATION *set = (void *)((char *)sets + offset);
        assert(set->Size && set->Size <= bytes - offset);
        offset += set->Size;
        if (set->Type != CpuSetInformation || set->CpuSet.Group != affinity.Group ||
            !(affinity.Mask & ((KAFFINITY)1 << set->CpuSet.LogicalProcessorIndex)) ||
            (set->CpuSet.Allocated && !set->CpuSet.AllocatedToTargetProcess))
            continue;
        if (!have_first) {
            have_first = true;
            pair[0] = set->CpuSet.Id;
            first_core = set->CpuSet.CoreIndex;
            assert(SetThreadSelectedCpuSets(thread, pair, 1));
            assert(scoop_platform_physical_processor_count(8) == 1);
        } else {
            pair[1] = set->CpuSet.Id;
            assert(SetThreadSelectedCpuSets(thread, pair, 2));
            assert(scoop_platform_physical_processor_count(8) ==
                   (set->CpuSet.CoreIndex == first_core ? 1u : 2u));
            if (set->CpuSet.CoreIndex != first_core)
                break;
        }
    }
    assert(have_first && SetThreadSelectedCpuSets(thread, saved, saved_count));
    free(saved);
    free(sets);
}

static void mapping_case(size_t size, size_t alignment, size_t page) {
    ScoopPlatformError error = {0};
    void *mapping;
    assert(vm->reserve_read_write(size, alignment, &mapping, &error));
    assert((uintptr_t)mapping % alignment == 0);
    MEMORY_BASIC_INFORMATION info = query(mapping);
    assert(info.State == MEM_COMMIT && info.Protect == PAGE_READWRITE && info.RegionSize == size);
    void *reservation = info.AllocationBase;
    if (reservation != mapping)
        assert(query(reservation).State == MEM_RESERVE);
    unsigned char *bytes = mapping;
    for (size_t offset = 0; offset < size; offset += page)
        assert(bytes[offset] == 0);
    memset(mapping, 93, size);
    assert(vm->discard_pages(bytes + page, size - 2 * page, &error));
    for (size_t offset = 0; offset < page; ++offset) {
        assert(bytes[offset] == 93);
        assert(bytes[size - page + offset] == 93);
    }
    memset(bytes + page, 42, size - 2 * page);
    assert(bytes[page] == 42 && bytes[size - page - 1] == 42);
    assert(query(mapping).State == MEM_COMMIT);
    assert(!vm->discard_pages(bytes + 1, page, &error));
    assert(!vm->protect_none(bytes + 1, page, &error));
    assert(vm->protect_none(bytes + page, page, &error));
    assert(query(bytes + page).Protect == PAGE_NOACCESS);
    assert(!vm->discard_pages(bytes + page, page, &error));
    assert(bytes[0] == 93 && bytes[size - 1] == 93);
    assert(vm->release_mapping(mapping, size, &error));
    assert(query(reservation).State == MEM_FREE);
    assert(query(bytes + size - 1).State == MEM_FREE);
}

int wmain(int argc, uint16_t **argv) {
    (void)argc;
    (void)argv;
    grow_stack(16);
    ScoopPlatformThread thread;
    assert(scoop_runtime_platform_thread_create(&thread, worker, NULL) == 0);
    assert(scoop_runtime_platform_thread_join(thread) == 0);
    size_t page = vm->page_size();
    assert(page >= 4096 && scoop_platform_physical_processor_count(8) != 0);
    GROUP_AFFINITY allowed;
    assert(GetThreadGroupAffinity(GetCurrentThread(), &allowed) && allowed.Mask);
    check_selected_cpu_sets(allowed);
    DWORD_PTR one = allowed.Mask & (0 - allowed.Mask);
    DWORD_PTR previous = SetThreadAffinityMask(GetCurrentThread(), one);
    assert(previous != 0);
    assert(scoop_platform_physical_processor_count(8) == 1);
    assert(SetThreadAffinityMask(GetCurrentThread(), previous) != 0);
    ScoopPlatformError error = {0};
    void *mapping = NULL;
    assert(!vm->reserve_read_write(0, page, &mapping, &error));
    assert(!vm->reserve_read_write(page, page * 3, &mapping, &error));
    assert(!vm->reserve_read_write(SIZE_MAX, page, &mapping, &error));
    for (unsigned iteration = 0; iteration < 4; ++iteration) {
        mapping_case(page * 3, page, page);
        mapping_case(128 * 1024, 64 * 1024, page);
        mapping_case(16 * 1024 * 1024, 16 * 1024 * 1024, page);
    }
    uint64_t current, peak;
    scoop_platform_resident_memory(&current, &peak);
    assert(current != 0 && peak >= current);
    puts("aligned regions, whole reservations, discard/reuse, guards, stacks and RSS passed");
    return 0;
}
