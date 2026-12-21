/* STW marking slices, followed by complete reservation/copy/update and reclaim. */
#include <stdint.h>

#include "../profiling/gc.h"
#include "gc_internal.h"
#include "heap_internal.h"

#if defined(SCOOP_ENABLE_PROFILING) && SCOOP_ENABLE_PROFILING
static ScoopProfileGcCounters profile_counters(void) {
    const ScoopGcMetrics *metrics = &scoop_gc_heap_state.metrics;
    ScoopProfileGcCounters counters = {
        .root_slots = metrics->root_slots,
        .mark_tasks = metrics->mark_tasks,
        .traced_objects = metrics->traced_objects,
        .copied_bytes = scoop_gc_heap_state.copied_bytes,
    };
    for (size_t index = 0; index < SCOOP_GC_MAX_WORKERS; index++) {
        counters.worker_cpu_ns += metrics->worker_cpu_ns[index];
    }
    return counters;
}
#endif

static void record_pause(uint64_t elapsed, bool minor) {
    ScoopGcMetrics *metrics = &scoop_gc_heap_state.metrics;
    metrics->pause_ns += elapsed;
    if (elapsed > metrics->maximum_pause_ns) {
        metrics->maximum_pause_ns = elapsed;
    }
    if (minor) {
        scoop_gc_heap_state.minor_pause_ns += elapsed;
    } else {
        scoop_gc_heap_state.full_pause_ns += elapsed;
    }
    static const uint64_t bounds[] = {10000, 50000, 100000, 500000, 1000000, 5000000, 10000000};
    size_t bucket = 0;
    while (bucket < 7 && elapsed > bounds[bucket]) {
        bucket++;
    }
    scoop_gc_heap_state.pause_buckets[bucket]++;
}

typedef enum CollectionRequest {
    COLLECT_MINOR,
    COLLECT_FULL,
    COLLECT_INCREMENT,
    COLLECT_MINOR_INCREMENT,
} CollectionRequest;

static bool plan_collection(bool minor, ScoopGcSurvivors *survivors) {
    ScoopGcMetrics *metrics = &scoop_gc_heap_state.metrics;
    uint64_t phase = scoop_gc_monotonic_ns();
    uint64_t copied = metrics->copy_ns;
    bool planned = scoop_gc_heap_plan_moving_locked(minor, survivors);
    uint64_t ended = scoop_gc_monotonic_ns();
    metrics->plan_ns += ended - phase - (metrics->copy_ns - copied);
    scoop_profile_gc_phase(SCOOP_PROFILE_GC_PLAN, phase, ended);
    return planned;
}

static bool collect(CollectionRequest request) {
    uint64_t requested = scoop_gc_monotonic_ns();
    if (!scoop_gc_stop_world()) {
        return false;
    }
    uint64_t started = scoop_gc_monotonic_ns();
    scoop_gc_heap_lock();
    scoop_gc_roots_lock();
    ScoopGcMetrics *metrics = &scoop_gc_heap_state.metrics;
    scoop_profile_gc_slice_start(profile_counters());
    metrics->stop_wait_ns += started - requested;
    scoop_gc_set_pin_frames_locked(true);
    bool minor = request == COLLECT_MINOR && !scoop_gc_stress_move_enabled() &&
                 !scoop_gc_heap_state.full_only;
    uint64_t marked_count;
    ScoopGcSurvivors survivors;
    if (request == COLLECT_INCREMENT || request == COLLECT_MINOR_INCREMENT ||
        (minor && scoop_gc_heap_state.incremental_active)) {
        minor = scoop_gc_heap_state.incremental_active ? scoop_gc_heap_state.incremental_minor
                                                       : request == COLLECT_MINOR_INCREMENT;
        ScoopGcSliceResult result = scoop_gc_trace_slice(minor, request == COLLECT_MINOR);
        if (result == SCOOP_GC_TRACE_PENDING) {
            goto resume;
        }
        if (result == SCOOP_GC_TRACE_COMPLETE) {
            scoop_gc_retire_allocations();
            marked_count = scoop_gc_mark_complete(minor);
            scoop_gc_heap_state.incremental_active = false;
            if (minor) {
                scoop_gc_mark_restore_remembered();
            }
            if (plan_collection(minor, &survivors) || !minor) {
                goto marked;
            }
            metrics->promotion_fallbacks++;
        }
        /* No copies or forwarding were published. Restart from the current full graph. */
        scoop_profile_gc_cycle_end(false);
        scoop_gc_mark_dispose();
        scoop_gc_heap_state.incremental_active = false;
        collection_active = false;
        minor = false;
    }
    if (scoop_gc_heap_state.incremental_active) {
        /* No movement or retirement has occurred; restart from the current graph. */
        scoop_profile_gc_cycle_end(false);
        scoop_gc_mark_dispose();
        scoop_gc_heap_state.incremental_active = false;
        collection_active = false;
    }
    scoop_gc_retire_allocations();
    for (;;) {
        marked_count = scoop_gc_trace_complete(minor);
        if (plan_collection(minor, &survivors) || !minor) {
            break;
        }
        /* No copies or forwarding were published by a failed reservation. */
        scoop_profile_gc_cycle_end(false);
        scoop_gc_mark_dispose();
        metrics->promotion_fallbacks++;
        collection_active = false;
        minor = false;
    }

marked:
    scoop_gc_relocate(minor, survivors.objects != 0);
    metrics->minor_collections += minor;
    metrics->full_collections += !minor;

    scoop_gc_mark_dispose();
    uint64_t phase = scoop_gc_monotonic_ns();
    uint64_t returned = metrics->vm_return_ns;
    scoop_gc_heap_finish_collection_locked(marked_count, minor, &survivors);
    uint64_t ended = scoop_gc_monotonic_ns();
    metrics->reclaim_ns += ended - phase - (metrics->vm_return_ns - returned);
    scoop_profile_gc_phase(SCOOP_PROFILE_GC_RECLAIM, phase, ended);
    scoop_profile_gc_cycle_end(true);
resume:
    scoop_gc_set_pin_frames_locked(false);
    record_pause(scoop_gc_monotonic_ns() - started, minor);
    scoop_profile_gc_slice_finish(profile_counters());
    scoop_gc_roots_unlock();
    scoop_gc_heap_unlock();
    scoop_gc_resume_world();
    return true;
}

bool scoop_gc_collect_internal(void) { return collect(COLLECT_FULL); }

void scoop_gc_collect_explicit_internal(void) {
    scoop_gc_heap_lock();
    uint64_t before = scoop_gc_heap_state.metrics.full_collections;
    scoop_gc_heap_unlock();
    while (!scoop_gc_collect_internal()) {
        scoop_gc_heap_lock();
        bool completed = scoop_gc_heap_state.metrics.full_collections != before;
        scoop_gc_heap_unlock();
        if (completed) {
            return;
        }
    }
}

void scoop_gc_collect_minor_internal(void) { collect(COLLECT_MINOR); }

void scoop_gc_collect_incremental_internal(bool minor) {
    collect(minor ? COLLECT_MINOR_INCREMENT : COLLECT_INCREMENT);
}
