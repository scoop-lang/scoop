/* Acquire ordinary blocks from free lists or the next available region. */
#include <stdlib.h>
#include <string.h>

#include "heap_internal.h"

static void ensure_small_metadata(ScoopGcBlockMeta *block) {
    if (block->line_live == NULL) {
#if SCOOP_GC_TRACK_RELOCATION
        block->scanned = calloc(GC_BITMAP_WORDS, sizeof(uint64_t));
        if (block->scanned == NULL) {
            heap_fatal("out of memory allocating relocation coverage bitmap");
        }
#endif
        block->line_live = calloc(GC_LINE_BITMAP_WORDS, sizeof(uint64_t));
        if (block->line_live == NULL) {
            heap_fatal("out of memory allocating small-block side metadata");
        }
    }
}

static void reset_small_metadata(ScoopGcBlockMeta *block) {
    ensure_small_metadata(block);
    memset(block->starts, 0, GC_BITMAP_WORDS * sizeof(uint64_t));
    memset(block->marks, 0, GC_BITMAP_WORDS * sizeof(uint64_t));
    if (block->pins != NULL) {
        memset(block->pins, 0, GC_BITMAP_WORDS * sizeof(uint64_t));
    }
#if SCOOP_GC_TRACK_RELOCATION
    memset(block->scanned, 0, GC_BITMAP_WORDS * sizeof(uint64_t));
#endif
    memset(block->line_live, 0, GC_LINE_BITMAP_WORDS * sizeof(uint64_t));
}

static ScoopGcBlockMeta *take_small_block(bool allow_growth) {
    ScoopGcBlockMeta **link = &scoop_gc_heap_state.free_blocks;
    while (*link != NULL && (*link)->region->evacuation_source) {
        link = &(*link)->next_free;
    }
    ScoopGcBlockMeta *block = *link;
    if (block != NULL) {
        *link = block->next_free;
        block->next_free = NULL;
        return block;
    }
    ScoopGcRegion **available = &scoop_gc_heap_state.available_regions;
    while (*available != NULL && (*available)->evacuation_source) {
        available = &(*available)->next_available;
    }
    ScoopGcRegion *region = *available;
    if (region == NULL) {
        if (!allow_growth) {
            return NULL;
        }
        region = scoop_heap_region_create(GC_REGION_SIZE, false);
        if (region == NULL) {
            return NULL;
        }
        available = &scoop_gc_heap_state.available_regions;
    }
    block = &region->blocks[region->next_block];
    region->next_block += scoop_heap_block_stride();
    if (region->next_block == GC_REGION_BLOCKS) {
        *available = region->next_available;
        region->next_available = NULL;
    }
    return block;
}

ScoopGcBlockMeta *activate_small_block(ScoopGcBlockState state, bool allow_growth) {
    ScoopGcBlockMeta *block = take_small_block(allow_growth);
    if (block == NULL) {
        return NULL;
    }
    if (block->head->state != SCOOP_BLOCK_NEVER_USED && block->head->state != SCOOP_BLOCK_FREE) {
        heap_fatal("region allocator selected an active block");
    }
    reset_small_metadata(block);
    block->head->state = state;
    block->head->kind = SCOOP_BLOCK_KIND_SMALL;
    block->head->generation = SCOOP_GC_OLD;
    block->survivor = false;
    block->retained_young = false;
    block->exact_size = 0;
    block->live_bytes = 0;
    block->movable_live_bytes = 0;
    block->head->mark_index = SIZE_MAX;
    block->discard_pending = true;
    committed_bytes += GC_BLOCK_SIZE;
    active_block_heads++;
    if (state == SCOOP_BLOCK_EVACUATION_TARGET) {
        record_evacuation_target(block);
    }
    return block;
}
