/* Heap lifecycle and iteration over region-owned blocks. */
#include <stdio.h>
#include <stdlib.h>

#include "gc_internal.h"
#include "heap_internal.h"

_Noreturn void heap_fatal(const char *message) {
    fprintf(stderr, "scoop gc: %s\n", message);
    abort();
}

void lock_heap(void) {
    if (scoop_runtime_platform_mutex_lock(&heap_lock) != 0) {
        heap_fatal("failed to lock the heap");
    }
}

void unlock_heap(void) {
    if (scoop_runtime_platform_mutex_unlock(&heap_lock) != 0) {
        heap_fatal("failed to unlock the heap");
    }
}

void scoop_gc_heap_lock(void) { lock_heap(); }
void scoop_gc_heap_unlock(void) { unlock_heap(); }

size_t scoop_heap_block_bytes(const ScoopGcBlockMeta *block) {
    return block->region->large ? block->region->size : GC_BLOCK_SIZE;
}

void scoop_gc_heap_init(void) {
    if (scoop_gc_heap_state.ready) {
        heap_fatal("heap initialized more than once");
    }
    size_t page_size = scoop_platform_bundle()->mapping->page_size();
    if (page_size == 0 || GC_CHUNK_SIZE % page_size != 0 || page_size % GC_LINE_SIZE != 0) {
        heap_fatal("platform pages must contain whole GC lines and divide a mapping chunk");
    }
    scoop_gc_heap_state.page_size = page_size;
    scoop_gc_configure_heap();
    scoop_gc_heap_state.ready = true;
}

void require_heap(void) {
    if (!scoop_gc_heap_state.ready) {
        heap_fatal("heap used before initialization");
    }
}

#if SCOOP_ENABLE_GC_STRESS
bool scoop_gc_stress_move_enabled(void) {
    require_heap();
    return stress_move;
}
#endif

ScoopGcBlockMeta *scoop_heap_first_block(void) {
    ScoopGcRegion *region = scoop_gc_heap_state.regions;
    while (region != NULL && region->next_block == 0) {
        region = region->next;
    }
    return region == NULL ? NULL : region->blocks;
}

ScoopGcBlockMeta *scoop_heap_next_block(const ScoopGcBlockMeta *block) {
    ScoopGcRegion *region = block->region;
    if ((size_t)block->index + 1 < region->next_block) {
        return &region->blocks[block->index + 1];
    }
    region = region->next;
    while (region != NULL && region->next_block == 0) {
        region = region->next;
    }
    return region == NULL ? NULL : region->blocks;
}

bool bit_test(const uint64_t *bits, size_t index) {
    return ((bits[index / 64] >> (index % 64)) & UINT64_C(1)) != 0;
}

void bit_set(uint64_t *bits, size_t index) { bits[index / 64] |= UINT64_C(1) << (index % 64); }

void bit_clear(uint64_t *bits, size_t index) { bits[index / 64] &= ~(UINT64_C(1) << (index % 64)); }
