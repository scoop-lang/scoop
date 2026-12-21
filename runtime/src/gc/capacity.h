#ifndef SCOOP_GC_CAPACITY_H
#define SCOOP_GC_CAPACITY_H

#include "old_slots.h"

typedef enum RefillResult {
    REFILL_READY,
    REFILL_MINOR,
    REFILL_FULL,
    REFILL_INCREMENT,
    REFILL_MINOR_INCREMENT,
} RefillResult;

static inline bool exceeds_old_threshold(size_t bytes) {
    size_t occupied = committed_bytes;
    if (scoop_heap_uses_old_slots()) {
        occupied = scoop_gc_heap_state.old_pressure_bytes;
    } else if (scoop_heap_adaptive_nursery_enabled()) {
        occupied -= scoop_gc_heap_state.nursery_bytes;
    }
    return occupied > collection_threshold || bytes > collection_threshold - occupied;
}

/* Under the heap lock, decide before claiming any nursery blocks. */
static inline RefillResult nursery_request(bool after_full, bool after_step, size_t *limit) {
    size_t capacity = scoop_gc_heap_state.nursery_capacity;
    *limit = capacity;
    if (scoop_gc_heap_state.incremental_active && scoop_gc_heap_state.incremental_minor) {
        size_t extra = (capacity / 8) & ~(GC_BLOCK_SIZE - 1);
        *limit = capacity <= SIZE_MAX - extra ? capacity + extra : SIZE_MAX & ~(GC_BLOCK_SIZE - 1);
    }
    size_t old_request = scoop_heap_adaptive_nursery_enabled() ? 0 : GC_BLOCK_SIZE;
    if (!scoop_gc_heap_state.incremental_active && !after_full &&
        exceeds_old_threshold(old_request)) {
        bool incremental = scoop_gc_heap_state.incremental_enabled &&
                           scoop_heap_adaptive_nursery_enabled() &&
                           scoop_gc_heap_state.nursery_bytes < capacity;
        return incremental ? REFILL_INCREMENT : REFILL_FULL;
    }
    if (scoop_gc_heap_state.nursery_bytes >= capacity) {
        if (!scoop_gc_heap_state.incremental_active ||
            scoop_gc_heap_state.nursery_bytes >= *limit) {
            bool start_minor = !scoop_gc_heap_state.incremental_active &&
                               scoop_gc_heap_state.incremental_minor_enabled &&
                               scoop_heap_adaptive_nursery_enabled();
            return start_minor ? REFILL_MINOR_INCREMENT : REFILL_MINOR;
        }
    }
    if (scoop_gc_heap_state.incremental_active && !after_step) {
        return REFILL_INCREMENT;
    }
    return REFILL_READY;
}

void scoop_heap_adjust_capacity(size_t used, uint64_t live, size_t full_live, bool minor);

#endif
