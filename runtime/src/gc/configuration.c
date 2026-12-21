/* Heap and executor options are consumed at their respective initialization points. */
#include <errno.h>
#include <stdlib.h>
#include <string.h>

#include "mark_internal.h"

#undef collection_threshold
ScoopGcHeapState scoop_gc_heap_state = {
    .lock = SCOOP_PLATFORM_MUTEX_INIT,
    .collection_threshold = GC_INITIAL_THRESHOLD,
    .nursery_capacity = GC_NURSERY_MIN_CAPACITY,
    .nursery_minimum = GC_NURSERY_MIN_CAPACITY,
    .nursery_limit = GC_NURSERY_DEFAULT_MAX_CAPACITY,
    .nursery_floor = GC_NURSERY_MIN_CAPACITY,
    .old_slots_level = 2,
    .incremental_enabled = true,
};
#define collection_threshold (scoop_gc_heap_state.collection_threshold)

void scoop_gc_configure_heap(void) {
    const char *survivor = getenv("SCOOP_GC_SURVIVOR");
    if (survivor != NULL) {
        if (strcmp(survivor, "0") != 0 && strcmp(survivor, "1") != 0) {
            heap_fatal("SCOOP_GC_SURVIVOR must be 0 or 1");
        }
        scoop_gc_heap_state.survivor_enabled = strcmp(survivor, "1") == 0;
    }
    const char *promotion = getenv("SCOOP_GC_PROMOTE_IN_PLACE");
    if (promotion != NULL) {
        if (strcmp(promotion, "0") != 0 && strcmp(promotion, "1") != 0) {
            heap_fatal("SCOOP_GC_PROMOTE_IN_PLACE must be 0 or 1");
        }
        scoop_gc_heap_state.promote_in_place = strcmp(promotion, "1") == 0;
    }
    const char *incremental = getenv("SCOOP_GC_INCREMENTAL");
    if (incremental != NULL) {
        if (strcmp(incremental, "0") != 0 && strcmp(incremental, "1") != 0 &&
            strcmp(incremental, "2") != 0) {
            heap_fatal("SCOOP_GC_INCREMENTAL must be 0, 1 or 2");
        }
        scoop_gc_heap_state.incremental_enabled = strcmp(incremental, "0") != 0;
        scoop_gc_heap_state.incremental_minor_enabled = strcmp(incremental, "2") == 0;
    }
    const char *slots = getenv("SCOOP_GC_OLD_SLOTS");
    if (slots != NULL) {
        if (strcmp(slots, "0") != 0 && strcmp(slots, "1") != 0 && strcmp(slots, "2") != 0 &&
            strcmp(slots, "3") != 0) {
            heap_fatal("SCOOP_GC_OLD_SLOTS must be 0, 1, 2 or 3");
        }
        scoop_gc_heap_state.old_slots_level = (uint8_t)(slots[0] - '0');
    }
    const char *nursery = getenv("SCOOP_GC_NURSERY_MAX_MIB");
    if (nursery != NULL) {
        char *end;
        errno = 0;
        unsigned long long mib = strtoull(nursery, &end, 10);
        if (nursery[0] < '0' || nursery[0] > '9' || *end != '\0' || errno == ERANGE || mib == 0 ||
            mib > SIZE_MAX / GC_MIB) {
            heap_fatal("SCOOP_GC_NURSERY_MAX_MIB must be a positive representable MiB count");
        }
        scoop_gc_heap_state.nursery_limit = (size_t)mib * GC_MIB;
    }
#if SCOOP_ENABLE_GC_STRESS
    const char *stress = getenv("SCOOP_GC_STRESS_MOVE");
    stress_move = stress != NULL && strcmp(stress, "1") == 0;
    const char *minor = getenv("SCOOP_GC_STRESS_MINOR");
    scoop_gc_heap_state.stress_minor = minor != NULL && strcmp(minor, "1") == 0;
    if (stress_move || scoop_gc_heap_state.stress_minor) {
        size_t target = stress_move ? 0 : GC_BLOCK_SIZE;
        scoop_gc_heap_state.nursery_capacity = target;
        scoop_gc_heap_state.nursery_floor = target;
    }
#endif
    const char *full = getenv("SCOOP_GC_FULL_ONLY");
    scoop_gc_heap_state.full_only = full != NULL && strcmp(full, "1") == 0;
    const char *metrics = getenv("SCOOP_GC_STATS");
    scoop_gc_heap_state.print_metrics = metrics != NULL && strcmp(metrics, "1") == 0;
}

/* Worker settings have historically been read on the first tracing pass. */
size_t scoop_gc_configure_workers(bool *forced) {
    size_t count;
    const char *setting = getenv("SCOOP_GC_WORKERS");
    if (setting != NULL) {
        char *end = NULL;
        unsigned long requested = strtoul(setting, &end, 10);
        if (setting == end || *end != '\0' || requested == 0 || requested > SCOOP_GC_MAX_WORKERS) {
            heap_fatal("SCOOP_GC_WORKERS must be an integer from 1 to 16");
        }
        count = (size_t)requested;
        *forced = true;
    } else {
        *forced = false;
#if defined(SCOOP_GC_SERIAL)
        count = 1;
#else
        count = scoop_platform_physical_processor_count(GC_MARK_DEFAULT_MAX_WORKERS);
#endif
    }
    return count > GC_MARK_MAX_WORKERS ? GC_MARK_MAX_WORKERS : count;
}
