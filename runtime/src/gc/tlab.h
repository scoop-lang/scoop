#ifndef SCOOP_GC_TLAB_H
#define SCOOP_GC_TLAB_H

#include "capacity.h"
#include "mutator_internal.h"

static void record_nursery_block(ScoopGcBlockMeta *block) {
    block->head->generation = SCOOP_GC_YOUNG;
    block->next_collection = scoop_gc_heap_state.young_blocks;
    scoop_gc_heap_state.young_blocks = block;
    scoop_gc_heap_state.nursery_bytes += GC_BLOCK_SIZE;
}

static void publish_tlab(ScoopGcMutator *mutator, ScoopGcBlockMeta *block) {
    mutator->allocation_block = block;
    ScoopAllocationContext *allocation = &mutator->allocation;
    allocation->block_start = block_base(block);
    allocation->starts = block->starts;
    allocation->limit = allocation->block_start + GC_BLOCK_SIZE;
    allocation->cursor = allocation->block_start + GC_LINE_SIZE;
}

static RefillResult refill_nursery(ScoopGcMutator *mutator, bool after_full, bool after_step) {
    if (mutator->reserved_count != 0) {
        publish_tlab(mutator, mutator->reserved_blocks[--mutator->reserved_count]);
        return REFILL_READY;
    }
    lock_heap();
    size_t limit;
    RefillResult request = nursery_request(after_full, after_step, &limit);
    if (request != REFILL_READY) {
        unlock_heap();
        return request;
    }
    ScoopGcBlockMeta *block = activate_small_block(SCOOP_BLOCK_MUTATOR, true);
    if (block == NULL) {
        unlock_heap();
        return REFILL_FULL;
    }
    record_nursery_block(block);
    if (scoop_heap_adaptive_nursery_enabled()) {
        while (mutator->reserved_count < GC_TLAB_RESERVE_BLOCKS &&
               scoop_gc_heap_state.nursery_bytes < limit) {
            ScoopGcBlockMeta *reserve = activate_small_block(SCOOP_BLOCK_MUTATOR, true);
            if (reserve == NULL) {
                break;
            }
            record_nursery_block(reserve);
            mutator->reserved_blocks[mutator->reserved_count++] = reserve;
        }
    }
    unlock_heap();
    publish_tlab(mutator, block);
    return REFILL_READY;
}

static void *allocate_nursery(ScoopGcMutator *mutator, size_t size, size_t alignment) {
    bool full_attempted = false;
    bool step_attempted = false;
    for (;;) {
        void *object = scoop_heap_bump(&mutator->allocation.cursor, mutator->allocation.limit, size,
                                       alignment);
        if (object != NULL) {
            return object;
        }
        scoop_gc_reset_current_allocation(mutator);
        RefillResult refill = refill_nursery(mutator, full_attempted, step_attempted);
        if (refill == REFILL_READY) {
            continue;
        }
        if (refill == REFILL_INCREMENT || refill == REFILL_MINOR_INCREMENT) {
            scoop_gc_collect_incremental_internal(refill == REFILL_MINOR_INCREMENT);
            step_attempted = true;
        } else if (refill == REFILL_MINOR) {
            /* Another mutator can claim the newly emptied nursery before
             * this mutator resumes. Capacity contention is not heap OOM. */
            scoop_gc_collect_minor_internal();
            full_attempted = false;
        } else if (!full_attempted) {
            full_attempted = scoop_gc_collect_internal();
        } else {
            heap_fatal("GC heap exhausted allocating a regular object");
        }
        scoop_gc_nursery_retry_test_point();
    }
}

#endif
