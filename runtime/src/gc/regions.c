/* Aligned mappings retain an owner pointer in their reserved first line. */
#include <stdlib.h>

#include "heap_internal.h"
#include "../platform/platform.h"

static void release_mapping(void *base, size_t size) {
    ScoopPlatformError error = {0};
    if (!scoop_platform_bundle()->mapping->release_mapping(base, size, &error)) {
        heap_fatal(scoop_platform_error_message(error.code));
    }
}

size_t scoop_heap_large_mapping_size(size_t exact_size) {
    if (exact_size > SIZE_MAX - GC_LINE_SIZE - (GC_CHUNK_SIZE - 1)) {
        heap_fatal("large object mapping size overflows");
    }
    return (GC_LINE_SIZE + exact_size + GC_CHUNK_SIZE - 1) & ~(GC_CHUNK_SIZE - 1);
}

static void *map_aligned(size_t size, size_t alignment) {
    const ScoopMappingOps *vm = scoop_platform_bundle()->mapping;
    void *mapping = NULL;
    ScoopPlatformError error = {0};
    if (!vm->reserve_read_write(size, alignment, &mapping, &error)) {
        return NULL;
    }
    return mapping;
}

ScoopGcRegion *scoop_heap_region_create(size_t size, bool large) {
    void *mapping = map_aligned(size, large ? GC_CHUNK_SIZE : GC_REGION_SIZE);
    if (mapping == NULL) {
        return NULL;
    }
    ScoopGcRegion *region = calloc(1, sizeof *region);
    if (region == NULL) {
        heap_fatal("out of memory allocating region metadata");
    }
    region->base = (uintptr_t)mapping;
    region->size = size;
    region->large = large;
    region->cards = calloc(size >> GC_CARD_SHIFT, 1);
    size_t group_count = size >> (GC_CARD_SHIFT + GC_CARD_GROUP_SHIFT);
    region->card_groups = calloc(group_count, sizeof *region->card_groups);
    size_t block_count = large ? 1 : GC_REGION_BLOCKS;
    region->blocks = calloc(block_count, sizeof *region->blocks);
    region->heads = calloc(block_count, sizeof *region->heads);
    if (!large) {
        region->starts = calloc(block_count * GC_BITMAP_WORDS, sizeof *region->starts);
        region->marks = calloc(block_count * GC_BITMAP_WORDS, sizeof *region->marks);
    }
    if (region->cards == NULL || region->card_groups == NULL || region->blocks == NULL ||
        region->heads == NULL || (!large && (region->starts == NULL || region->marks == NULL))) {
        heap_fatal("out of memory allocating region side tables");
    }
    for (size_t index = 0; index < group_count; index++) {
        atomic_init(&region->card_groups[index].next, NULL);
        region->card_groups[index].region = region;
    }
    for (size_t index = 0; index < block_count; index++) {
        region->blocks[index].region = region;
        region->blocks[index].index = (uint16_t)index;
        region->blocks[index].head = &region->heads[index];
        if (!large) {
            region->blocks[index].starts = &region->starts[index * GC_BITMAP_WORDS];
            region->blocks[index].marks = &region->marks[index * GC_BITMAP_WORDS];
        }
    }
    *(ScoopGcRegion **)mapping = region;
    region->next = scoop_gc_heap_state.regions;
    scoop_gc_heap_state.regions = region;
    if (!large) {
#if SCOOP_ENABLE_GC_STRESS
        /* Quarantine can protect a whole page without covering the owner or
         * another allocated block, even on kernels with 64 KiB pages. */
        region->next_block = scoop_heap_block_stride();
#endif
        region->next_available = scoop_gc_heap_state.available_regions;
        scoop_gc_heap_state.available_regions = region;
    }
    scoop_heap_page_map_publish(region);
    scoop_gc_heap_state.metrics.region_mappings++;
    return region;
}

void scoop_heap_region_destroy(ScoopGcRegion *region) {
    scoop_heap_page_map_remove(region);
    release_mapping((void *)region->base, region->size);
    scoop_gc_heap_state.metrics.unmapped_bytes += region->size;
    size_t count = region->large ? 1 : GC_REGION_BLOCKS;
    for (size_t index = 0; index < count; index++) {
        ScoopGcBlockMeta *block = &region->blocks[index];
        free(block->pins);
#if SCOOP_GC_TRACK_RELOCATION
        free(block->scanned);
#endif
        free(block->line_live);
    }
    free(region->blocks);
    free(region->heads);
    free(region->starts);
    free(region->marks);
    free(region->cards);
    free(region->card_groups);
    free(region);
}

/* A large object owns an entire contiguous mapping. */
ScoopGcBlockMeta *activate_large_block(size_t exact_size, ScoopGcBlockState state) {
    ScoopGcRegion *region =
        scoop_heap_region_create(scoop_heap_large_mapping_size(exact_size), true);
    if (region == NULL) {
        return NULL;
    }
    ScoopGcBlockMeta *block = region->blocks;
    block->head->state = state;
    block->head->kind = SCOOP_BLOCK_KIND_LARGE;
    block->head->generation = SCOOP_GC_OLD;
    block->survivor = false;
    block->retained_young = false;
    block->exact_size = exact_size;
    block->head->mark_index = SIZE_MAX;
    region->next_block = 1;
    committed_bytes += region->size;
    active_block_heads++;
    if (state == SCOOP_BLOCK_EVACUATION_TARGET) {
        record_evacuation_target(block);
    }
    return block;
}
