#ifndef SCOOP_LINUX_CPU_TOPOLOGY_H
#define SCOOP_LINUX_CPU_TOPOLOGY_H

#include <errno.h>
#include <limits.h>
#include <sched.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>

/* The kernel exports each core as a comma-separated list of CPU numbers and ranges. */
static bool remove_siblings(const char *list, size_t cpu, size_t bytes, cpu_set_t *remaining) {
    bool includes_cpu = false;
    for (;;) {
        if (*list < '0' || *list > '9') return false;
        char *end;
        errno = 0;
        unsigned long first = strtoul(list, &end, 10);
        unsigned long last = first;
        if (*end == '-') {
            list = end + 1;
            if (*list < '0' || *list > '9') return false;
            last = strtoul(list, &end, 10);
        }
        if (errno || last < first) return false;
        if (first <= cpu && cpu <= last) includes_cpu = true;
        for (size_t i = first; i < bytes * CHAR_BIT && i <= last; ++i)
            CPU_CLR_S(i, bytes, remaining);
        if (*end == '\0' || (*end == '\n' && end[1] == '\0')) return includes_cpu;
        if (*end != ',') return false;
        list = end + 1;
    }
}

static size_t count_linux_cores(const char *root, cpu_set_t *allowed, size_t bytes, size_t limit) {
    size_t logical = (size_t)CPU_COUNT_S(bytes, allowed);
    size_t fallback = logical < limit ? logical : limit;
    size_t cores = 0;
    char *list = NULL;
    size_t capacity = 0;
    for (size_t cpu = 0; cpu < bytes * CHAR_BIT && cores < limit; ++cpu) {
        if (!CPU_ISSET_S(cpu, bytes, allowed)) continue;
        char path[PATH_MAX];
        snprintf(path, sizeof path, "%s/cpu%zu/topology/core_cpus_list", root, cpu);
        FILE *file = fopen(path, "re");
        if (!file) {
            snprintf(path, sizeof path, "%s/cpu%zu/topology/thread_siblings_list", root, cpu);
            file = fopen(path, "re");
        }
        bool valid = file && getline(&list, &capacity, file) > 0 &&
                     remove_siblings(list, cpu, bytes, allowed);
        if (file) fclose(file);
        if (!valid) {
            cores = fallback;
            break;
        }
        ++cores;
    }
    free(list);
    return cores;
}

#endif
