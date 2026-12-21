/* One complete STW trace or one resumable slice. Movement follows completion. */
#include "../profiling/gc.h"
#include "gc_internal.h"
#include "heap_internal.h"

static void mark_roots(void) {
    uint64_t phase = scoop_gc_monotonic_ns();
    scoop_gc_mark_roots();
    uint64_t ended = scoop_gc_monotonic_ns();
    scoop_gc_heap_state.metrics.root_scan_ns += ended - phase;
    scoop_profile_gc_phase(SCOOP_PROFILE_GC_ROOTS, phase, ended);
}

uint64_t scoop_gc_trace_complete(bool minor) {
    ScoopGcMetrics *metrics = &scoop_gc_heap_state.metrics;
    scoop_profile_gc_cycle_begin(minor, false);
    size_t block_count = scoop_gc_heap_begin_collection_locked(minor);
    scoop_gc_mark_begin(minor, block_count);
    mark_roots();
    uint64_t phase;
    uint64_t ended;
    if (minor) {
        phase = scoop_gc_monotonic_ns();
        scoop_gc_mark_remembered();
        ended = scoop_gc_monotonic_ns();
        metrics->remembered_scan_ns += ended - phase;
        scoop_profile_gc_phase(SCOOP_PROFILE_GC_REMEMBERED, phase, ended);
    }
    phase = scoop_gc_monotonic_ns();
    uint64_t marked_count = scoop_gc_mark_finish(minor);
    ended = scoop_gc_monotonic_ns();
    metrics->mark_ns += ended - phase;
    scoop_profile_gc_phase(SCOOP_PROFILE_GC_MARK, phase, ended);
    return marked_count;
}

ScoopGcSliceResult scoop_gc_trace_slice(bool minor, bool finish) {
    ScoopGcHeapState *heap = &scoop_gc_heap_state;
    bool first = !heap->incremental_active;
    if (first) {
        scoop_profile_gc_cycle_begin(minor, true);
        heap->incremental_blocks = scoop_gc_heap_begin_collection_locked(minor);
        scoop_gc_mark_begin(minor, heap->incremental_blocks);
        heap->incremental_active = true;
        heap->incremental_minor = minor;
    } else {
        size_t total_blocks = heap->incremental_blocks;
        for (ScoopGcBlockMeta *block = heap->young_blocks; block != heap->incremental_young_head;
             block = block->next_collection) {
            block->head->mark_index = total_blocks++;
        }
        scoop_gc_mark_resume(heap->incremental_blocks, total_blocks);
        heap->incremental_blocks = total_blocks;
    }
    heap->incremental_young_head = heap->young_blocks;
    mark_roots();
    uint64_t phase = scoop_gc_monotonic_ns();
    bool prepared = true;
    if (first && !minor) {
        /* All generations are traced from current roots; pre-cycle cards are redundant. */
        scoop_heap_clear_dirty_card_groups(false);
    } else {
        prepared = scoop_gc_mark_dirty_groups(minor, first);
    }
    uint64_t ended = scoop_gc_monotonic_ns();
    heap->metrics.remembered_scan_ns += ended - phase;
    scoop_profile_gc_phase(SCOOP_PROFILE_GC_REMEMBERED, phase, ended);
    if (!prepared) {
        return SCOOP_GC_RESTART_FULL;
    }
    scoop_gc_mark_publish();
    phase = scoop_gc_monotonic_ns();
    bool finished = scoop_gc_mark_step(finish);
    ended = scoop_gc_monotonic_ns();
    heap->metrics.mark_ns += ended - phase;
    scoop_profile_gc_phase(SCOOP_PROFILE_GC_MARK, phase, ended);
    return finished ? SCOOP_GC_TRACE_COMPLETE : SCOOP_GC_TRACE_PENDING;
}
