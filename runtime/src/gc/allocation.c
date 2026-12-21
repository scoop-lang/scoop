/* Mutator allocation paths: owner-only TLAB bump/refill and large objects. */
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>

#include "mutator_internal.h"
#include "../gc_binding/object.h"
#include "gc_internal.h"
#include "heap_internal.h"
#include "allocation_metadata.h"
#include "tlab.h"

_Static_assert(GC_WORDS_PER_BLOCK * 8 == GC_BLOCK_SIZE,
               "generated TLAB metadata geometry drifted");
_Static_assert(GC_LINE_SIZE % SCOOP_MAXIMUM_MANAGED_ALIGNMENT == 0,
               "GC line starts must satisfy every managed alignment");
_Static_assert(GC_REGULAR_MAX / sizeof(uint64_t) <= UINT16_MAX,
               "regular object sizes must fit exact side metadata");

void *scoop_heap_bump(char **cursor, char *limit, size_t size, size_t alignment) {
    if (*cursor == NULL) {
        return NULL;
    }
    char *object = (char *)scoop_gc_align_address((uintptr_t)*cursor, alignment);
    if (object > limit || size > (size_t)(limit - object)) {
        return NULL;
    }
    *cursor = object + size;
    return object;
}

static void *allocate_old(size_t size, size_t alignment) {
    bool collected = false;
    for (;;) {
        lock_heap();
        if (scoop_gc_heap_state.incremental_active) {
            unlock_heap();
            collected = scoop_gc_collect_internal();
            continue;
        }
        if (!collected && scoop_heap_uses_old_slots() && exceeds_old_threshold(size)) {
            unlock_heap();
            collected = scoop_gc_collect_internal();
            continue;
        }
        char **cursor = &scoop_gc_heap_state.old_cursor;
        char **limit = &scoop_gc_heap_state.old_limit;
        void *object = scoop_heap_bump(cursor, *limit, size, alignment);
        if (object == NULL && scoop_heap_take_free_run(&free_runs, size, cursor, limit)) {
            object = scoop_heap_bump(cursor, *limit, size, alignment);
        }
        size_t requested = scoop_heap_uses_old_slots() ? size : GC_BLOCK_SIZE;
        if (object == NULL && (collected || !exceeds_old_threshold(requested))) {
            ScoopGcBlockMeta *block = activate_small_block(SCOOP_BLOCK_MUTATOR, true);
            if (block != NULL) {
                *cursor = (char *)block_base(block) + GC_LINE_SIZE;
                *limit = (char *)block_base(block) + GC_BLOCK_SIZE;
                object = scoop_heap_bump(cursor, *limit, size, alignment);
            }
        }
        if (object != NULL) {
            scoop_heap_note_old_bytes(size);
        }
        unlock_heap();
        if (object != NULL) {
            return object;
        }
        if (collected) {
            heap_fatal("GC heap exhausted allocating a pretenured object");
        }
        collected = scoop_gc_collect_internal();
    }
}

#if SCOOP_ENABLE_GC_STRESS
static void *allocate_small_stress(size_t size, bool pretenured) {
    lock_heap();
    ScoopGcBlockMeta *block = activate_small_block(SCOOP_BLOCK_MUTATOR, true);
    if (block != NULL && !pretenured) {
        record_nursery_block(block);
    }
    unlock_heap();
    if (block == NULL) {
        heap_fatal("stress heap exhausted by permanently quarantined blocks");
    }
    void *object = (char *)block_base(block) + GC_LINE_SIZE;
    if ((char *)object + size > (char *)block_base(block) + GC_BLOCK_SIZE) {
        heap_fatal("stress small allocation exceeds its block");
    }
    return object;
}
#endif

static void *allocate_large(size_t size, ScoopGcBlockMeta **allocated_block) {
    bool collected = false;
    for (;;) {
        lock_heap();
        if (scoop_gc_heap_state.incremental_active) {
            unlock_heap();
            collected = scoop_gc_collect_internal();
            continue;
        }
        size_t span = scoop_heap_large_mapping_size(size);
        size_t requested = scoop_heap_uses_old_slots() ? size : span;
        bool threshold_exceeded = !collected && exceeds_old_threshold(requested);
        ScoopGcBlockMeta *block =
            threshold_exceeded ? NULL : activate_large_block(size, SCOOP_BLOCK_MUTATOR);
        if (block != NULL) {
            scoop_heap_note_old_bytes(size);
        }
        unlock_heap();
        if (block != NULL) {
            *allocated_block = block;
            return (char *)block_base(block) + GC_LINE_SIZE;
        }
        if (collected) {
            heap_fatal("GC heap exhausted allocating a large object");
        }
        collected = scoop_gc_collect_internal();
    }
}

#if SCOOP_ENABLE_GC_STRESS
static void *allocate_large_stress(size_t size, ScoopGcBlockMeta **allocated_block) {
    lock_heap();
    ScoopGcBlockMeta *block = activate_large_block(size, SCOOP_BLOCK_MUTATOR);
    unlock_heap();
    if (block == NULL) {
        heap_fatal("stress heap exhausted by permanently quarantined blocks");
    }
    *allocated_block = block;
    return (char *)block_base(block) + GC_LINE_SIZE;
}
#endif

static void record_allocation(ScoopGcMutator *mutator, size_t size, bool nursery) {
    ScoopGcAllocationCounters *counters = &mutator->counters;
    _Atomic(uint64_t) *objects = nursery ? &counters->nursery_objects : &counters->direct_objects;
    _Atomic(uint64_t) *bytes = nursery ? &counters->nursery_bytes : &counters->direct_bytes;
    atomic_store_explicit(objects,
                          atomic_load_explicit(objects, memory_order_relaxed) + 1,
                          memory_order_relaxed);
    atomic_store_explicit(bytes,
                          atomic_load_explicit(bytes, memory_order_relaxed) + size,
                          memory_order_relaxed);
}

static void initialize_small_allocation(ScoopGcMutator *mutator, ScoopGcBlockMeta *block,
                                        void *object, const ScoopTypeDescriptor *td, size_t size,
                                        bool nursery) {
    memset(object, 0, size);
    scoop_gc_set_object_type(object, td);
    if (nursery) {
        scoop_heap_record_small_metadata(block, object, size, true);
    } else {
        record_small_object(block, object, size);
    }
    record_allocation(mutator, size, nursery);
}

static void finish_small_allocation(ScoopGcMutator *mutator, void *object,
                                    const ScoopTypeDescriptor *td, size_t size) {
    ScoopGcBlockMeta *block = mutator->allocation_block;
    if (block == NULL || (uintptr_t)object < (uintptr_t)block_base(block) ||
        (uintptr_t)object - (uintptr_t)block_base(block) >= GC_BLOCK_SIZE) {
        block = pointer_block(object);
    }
    if (object == NULL || td == NULL || size > GC_REGULAR_MAX ||
        (uintptr_t)object % scoop_gc_type_alignment(td) != 0 || block == NULL) {
        heap_fatal("invalid inline TLAB allocation");
    }
    initialize_small_allocation(mutator, block, object, td, size,
                                block->head->generation == SCOOP_GC_YOUNG);
}

void scoop_runtime_finish_tlab_alloc(void *object, const ScoopTypeDescriptor *td, uint64_t size) {
    /* Generated code has already aligned and bounded this nursery bump. */
    ScoopGcMutator *mutator = scoop_gc_current_mutator();
    initialize_small_allocation(mutator, mutator->allocation_block, object, td, size, true);
}

void *scoop_gc_alloc_internal(const ScoopTypeDescriptor *td, size_t size) {
    if (td == NULL) {
        heap_fatal("allocation has no TypeDescriptor");
    }
    ScoopGcMutator *mutator = scoop_gc_current_mutator();
    size = scoop_gc_allocation_size(td, size);
#if SCOOP_ENABLE_GC_STRESS
    bool stress = scoop_gc_stress_move_enabled();
    if (stress) {
        scoop_gc_reset_allocation(mutator);
        scoop_gc_collect_internal();
        if (mutator->allocation.cursor != NULL || mutator->allocation.limit != NULL) {
            heap_fatal("stress collection published a mutator TLAB");
        }
    }
#endif
    if (size <= GC_REGULAR_MAX) {
        void *object =
#if SCOOP_ENABLE_GC_STRESS
            stress ? allocate_small_stress(size, scoop_gc_type_has_release(td)) :
#endif
                         scoop_gc_type_has_release(td)
                           ? allocate_old(size, scoop_gc_type_alignment(td))
                           : allocate_nursery(mutator, size, scoop_gc_type_alignment(td));
        finish_small_allocation(mutator, object, td, size);
        return object;
    }
    ScoopGcBlockMeta *block;
    void *object =
#if SCOOP_ENABLE_GC_STRESS
        stress ? allocate_large_stress(size, &block) :
#endif
                 allocate_large(size, &block);
    memset(object, 0, size);
    ScoopObjectHeader *header = object;
    scoop_gc_set_object_type(object, td);
    header->gc_word = 0;
    publish_large_object(block, false);
    record_allocation(mutator, size, false);
    return object;
}
