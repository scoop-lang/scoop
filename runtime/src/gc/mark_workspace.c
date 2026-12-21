/* Storage lives across slices, but entries expire at the end of the cycle. */
#include <stdlib.h>

#include "mark_internal.h"
#include "old_slots.h"

void scoop_gc_mark_visit_live(ScoopGcLiveEntryVisitor visitor, void *context) {
    for (size_t index = 0; index < scoop_gc_worker_count(); index++) {
        for (ScoopGcLiveChunk *chunk = scoop_gc_marker.workers[index].live; chunk != NULL;
             chunk = chunk->next) {
            for (size_t entry = 0; entry < chunk->used; entry++) {
                visitor(&chunk->objects[entry], context);
            }
        }
    }
}

static void release_spares(ScoopGcMarkWorker *worker) {
    while (worker->spare_live != NULL) {
        ScoopGcLiveChunk *next = worker->spare_live->next;
        free(worker->spare_live);
        worker->spare_live = next;
    }
}

void scoop_gc_mark_dispose(void) {
    for (size_t index = 0; index < GC_MARK_MAX_WORKERS; index++) {
        ScoopGcMarkWorker *worker = &scoop_gc_marker.workers[index];
        for (size_t offset = 0; offset < worker->queue.count; offset++) {
            size_t slot = (worker->queue.first + offset) % worker->queue.capacity;
            ScoopGcMarkTask task = worker->queue.tasks[slot];
            if (task.kind == SCOOP_MARK_DIRTY_TASK) {
                scoop_heap_clear_dirty_card_group(task.data.dirty.group);
            }
        }
        /* Keep only this round's capacity; no retired entry remains a live value. */
        release_spares(worker);
        worker->spare_live = worker->live;
        worker->live = NULL;
        worker->tail = NULL;
        while (worker->remembered_slots != NULL) {
            ScoopGcRememberedGroup *group = worker->remembered_slots;
            worker->remembered_slots = group->next;
            free(group);
        }
        worker->remembered_current = NULL;
        worker->remembered_complete = false;
        worker->queue.first = worker->queue.count = 0;
        worker->pending_objects = NULL;
        worker->pending_count = 0;
        worker->pending_scans = 0;
    }
    while (scoop_gc_marker.saved_cards != NULL) {
        ScoopGcSavedCardChunk *next = scoop_gc_marker.saved_cards->next;
        free(scoop_gc_marker.saved_cards);
        scoop_gc_marker.saved_cards = next;
    }
    scoop_gc_set_outstanding(0);
}

void scoop_gc_mark_release_workspace(void) {
    scoop_gc_mark_dispose();
    scoop_heap_clear_old_slots();
    for (size_t index = 0; index < GC_MARK_MAX_WORKERS; index++) {
        ScoopGcMarkWorker *worker = &scoop_gc_marker.workers[index];
        release_spares(worker);
        free(worker->queue.tasks);
        free(worker->blocks);
        worker->queue.tasks = NULL;
        worker->blocks = NULL;
        worker->queue.capacity = worker->block_capacity = 0;
    }
}
