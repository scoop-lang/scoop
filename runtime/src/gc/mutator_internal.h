#ifndef SCOOP_GC_MUTATOR_INTERNAL_H
#define SCOOP_GC_MUTATOR_INTERNAL_H

#include "../generated_entries.h"
#include "mutator.h"

#define GC_TLAB_RESERVE_BLOCKS 3

struct ScoopGcMutator {
    ScoopAllocationContext allocation;
    struct ScoopGcBlockMeta *allocation_block;
    struct ScoopGcBlockMeta *reserved_blocks[GC_TLAB_RESERVE_BLOCKS];
    size_t reserved_count;
    _Alignas(SCOOP_GC_ALLOCATION_COUNTERS_OFFSET) ScoopGcAllocationCounters counters;
};

_Static_assert(offsetof(ScoopGcMutator, allocation) == 0,
               "the generated TLAB context must be the mutator prefix");
_Static_assert(_Alignof(ScoopGcMutator) == SCOOP_GC_ALLOCATION_COUNTERS_OFFSET,
               "allocation counters must occupy a separate cache line");
_Static_assert(offsetof(ScoopGcMutator, counters) == SCOOP_GC_ALLOCATION_COUNTERS_OFFSET &&
                   sizeof(ScoopGcMutator) == 2 * SCOOP_GC_ALLOCATION_COUNTERS_OFFSET,
               "block reserves must fit existing mutator alignment space");

_Noreturn void scoop_gc_mutator_fatal(const char *message);

static inline ScoopGcMutator *scoop_gc_current_mutator(void) {
    ScoopAllocationContext *context = scoop_rt_allocation_context;
    if (context == NULL) {
        scoop_gc_mutator_fatal("unattached thread entered the Scoop allocator");
    }
    return (ScoopGcMutator *)context;
}

static inline void scoop_gc_reset_current_allocation(ScoopGcMutator *mutator) {
    mutator->allocation.cursor = NULL;
    mutator->allocation.limit = NULL;
    mutator->allocation_block = NULL;
}

static inline void scoop_gc_reset_allocation(ScoopGcMutator *mutator) {
    scoop_gc_reset_current_allocation(mutator);
    mutator->reserved_count = 0;
}

#endif
