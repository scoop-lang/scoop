/* Adaptive limits are changed only at a range update or a completed collection. */
#include "capacity.h"

static size_t nursery_target(size_t bytes, size_t minimum) {
    if (bytes < minimum) {
        return minimum;
    }
    if (bytes >= scoop_gc_heap_state.nursery_limit) {
        return scoop_gc_heap_state.nursery_limit;
    }
    return (bytes + GC_BLOCK_SIZE - 1) & ~(GC_BLOCK_SIZE - 1);
}

static void apply_nursery_range(void) {
    ScoopGcHeapState *heap = &scoop_gc_heap_state;
    heap->nursery_floor = nursery_target(heap->nursery_full_basis, heap->nursery_minimum);
    heap->nursery_capacity = nursery_target(heap->nursery_capacity, heap->nursery_floor);
}

bool scoop_rt_gc_set_nursery_range(int64_t min_mib, int64_t max_mib) {
    if (min_mib < 1 || max_mib < min_mib || (uint64_t)max_mib > SIZE_MAX / GC_MIB) {
        return false;
    }
    lock_heap();
    ScoopGcHeapState *heap = &scoop_gc_heap_state;
    heap->nursery_minimum = (size_t)min_mib * GC_MIB;
    heap->nursery_limit = (size_t)max_mib * GC_MIB;
    if (!heap->incremental_active && scoop_heap_adaptive_nursery_enabled()) {
        apply_nursery_range();
    }
    unlock_heap();
    return true;
}

static void adjust_nursery(size_t used, uint64_t live, bool minor) {
    if (!scoop_heap_adaptive_nursery_enabled()) {
        return;
    }
    ScoopGcHeapState *heap = &scoop_gc_heap_state;
    if (!minor) {
        heap->nursery_full_basis = committed_bytes / 2;
    }
    apply_nursery_range();
    size_t capacity = heap->nursery_capacity;
    if (used >= capacity - capacity / 4 && live >= used / 4) {
        capacity = capacity > heap->nursery_limit / 2 ? heap->nursery_limit : capacity * 2;
        heap->nursery_low_survival_collections = 0;
    } else if (used != 0 || !minor) {
        if (live < used / 16 || used == 0) {
            if (++heap->nursery_low_survival_collections == 4) {
                capacity = nursery_target(capacity / 2, heap->nursery_floor);
                heap->nursery_low_survival_collections = 0;
            }
        } else {
            heap->nursery_low_survival_collections = 0;
        }
    }
    heap->nursery_capacity = capacity;
}

void scoop_heap_adjust_capacity(size_t used, uint64_t live, size_t full_live, bool minor) {
    adjust_nursery(used, live, minor);
    if (!minor) {
        size_t basis = committed_bytes;
        if (scoop_heap_uses_old_slots()) {
            scoop_gc_heap_state.old_pressure_bytes = full_live;
            basis = full_live;
        }
        size_t next = basis > SIZE_MAX / 2 ? SIZE_MAX : basis * 2;
        collection_threshold = next > GC_INITIAL_THRESHOLD ? next : GC_INITIAL_THRESHOLD;
    }
}
