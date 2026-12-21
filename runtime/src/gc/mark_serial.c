/* One executor under stop-the-world, independent of the mutator count. */
#include "mark_task.h"

ScoopGcMarker scoop_gc_marker;

void scoop_gc_executor_prepare(bool minor) {
    (void)minor;
    if (!scoop_gc_marker.initialized) {
        bool forced;
        scoop_gc_configure_workers(&forced);
        scoop_gc_marker.initialized = true;
    }
}

void scoop_gc_executor_run(size_t task_limit) {
    if (!scoop_gc_marker.pending) {
        return;
    }
    ScoopGcMarkWorker *worker = &scoop_gc_marker.workers[0];
    uint64_t started = scoop_gc_thread_cpu_ns();
    size_t completed = 0;
    while (scoop_gc_marker.pending && (task_limit == 0 || completed < task_limit)) {
        ScoopGcMarkTask task;
        if (!scoop_gc_mark_queue_take(worker, &task)) {
            heap_fatal("serial marker has outstanding work without a task");
        }
        completed += run_task(worker, task, task_limit == 0 ? 0 : task_limit - completed);
        scoop_gc_mark_task_done();
    }
    worker->cpu_ns += scoop_gc_thread_cpu_ns() - started;
}

void scoop_gc_executor_run_fixed(void) { scoop_gc_executor_run(0); }

void scoop_gc_shutdown(void) {
    if (scoop_gc_marker.initialized) {
        scoop_gc_mark_release_workspace();
        scoop_gc_marker.initialized = false;
    }
}
