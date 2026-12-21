#ifndef SCOOP_GC_EVACUATION_COPY_H
#define SCOOP_GC_EVACUATION_COPY_H

#include "heap_internal.h"

/* A reserved target is not an object until copying replaces this header. */
typedef struct PendingMove {
    struct PendingMove *next;
    void **entry;
} PendingMove;

_Static_assert(sizeof(PendingMove) <= sizeof(ScoopObjectHeader) &&
                   _Alignof(PendingMove) <= _Alignof(ScoopObjectHeader),
               "pending move must fit in the unpublished target header");

typedef struct CopyTotals {
    uint64_t bytes;
    uint64_t objects;
} CopyTotals;

struct ScoopGcCopyBlock {
    ScoopGcCopyBlock *next;
    ScoopGcBlockMeta *block;
    PendingMove *first;
    PendingMove *last;
    CopyTotals totals;
};

void scoop_gc_copy_reserved(PendingMove *first, ScoopGcCopyBlock *groups);

#endif
