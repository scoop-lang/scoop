/* Only a completely reserved graph reaches the copy and forwarding phase. */
#include <string.h>

#include "../gc_binding/object.h"
#include "copy_metadata.h"
#include "evacuation_copy.h"
#include "mark_internal.h"

static CopyTotals copy_reserved_objects(PendingMove *move, ScoopGcBlockMeta *owned_block) {
    ScoopGcBlockMeta *target_block = owned_block;
    uintptr_t target_base = owned_block == NULL ? 0 : (uintptr_t)block_base(owned_block);
    CopyTotals totals = {0};
    ScoopGcCopyMetadata metadata = {0};
    while (move != NULL) {
        /* Copying destroys the temporary header, so take both fields first. */
        PendingMove *next = move->next;
        void **entry = move->entry;
        ScoopObjectHeader *source = *entry;
        size_t size = __atomic_load_n(&source->gc_word, __ATOMIC_RELAXED) & GC_SMALL_SIZE_MASK;
        ScoopGcBlockMeta *block;
        if (size == 0) {
            block = owned_block == NULL ? scoop_heap_known_object_block(move, false) : owned_block;
            size = block->exact_size;
        } else {
            if (target_block == NULL || (uintptr_t)move - target_base >= GC_BLOCK_SIZE) {
                target_block = scoop_heap_known_object_block(move, true);
                target_base = (uintptr_t)block_base(target_block);
            }
            block = target_block;
        }
        memcpy(move, source, size);
        if (size <= GC_REGULAR_MAX) {
            scoop_gc_copy_record_metadata(&metadata, block, (uintptr_t)move - target_base, size,
                                          totals.bytes);
        } else {
            scoop_gc_copy_finish_metadata(&metadata, totals.bytes);
            publish_large_object(block, true);
        }
        totals.bytes += size;
        __atomic_store_n(&source->gc_word, (uintptr_t)move | GC_FORWARDED_BIT, __ATOMIC_RELAXED);
        *entry = move;
        totals.objects++;
        move = next;
    }
    scoop_gc_copy_finish_metadata(&metadata, totals.bytes);
    return totals;
}

void scoop_gc_copy_run_task(ScoopGcCopyBlock *group) {
    group->totals = copy_reserved_objects(group->first, group->block);
}

void scoop_gc_copy_reserved(PendingMove *first, ScoopGcCopyBlock *groups) {
    CopyTotals totals = {0};
    if (groups != NULL) {
        size_t owner = 0;
        for (ScoopGcCopyBlock *group = groups; group != NULL; group = group->next) {
            scoop_gc_mark_queue_push(&scoop_gc_marker.workers[owner],
                                     (ScoopGcMarkTask){
                                         .kind = SCOOP_COPY_BLOCK_TASK,
                                         .data.copy_group = group,
                                     });
            owner = (owner + 1) % scoop_gc_worker_count();
        }
        scoop_gc_executor_run_fixed();
        for (ScoopGcCopyBlock *group = groups; group != NULL; group = group->next) {
            totals.bytes += group->totals.bytes;
            totals.objects += group->totals.objects;
        }
    } else {
        totals = copy_reserved_objects(first, NULL);
    }
    scoop_gc_heap_state.copied_bytes += totals.bytes;
    moved_objects += totals.objects;
}
