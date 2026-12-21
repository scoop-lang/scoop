/* Old-generation line runs, shared by placement and evacuation reservation. */
#include <stdlib.h>

#include "heap_internal.h"

void free_run_nodes(void) {
    while (free_runs != NULL) {
        ScoopGcFreeRun *next = free_runs->next;
        free(free_runs);
        free_runs = next;
    }
}

ScoopGcBlockMeta *scoop_heap_take_free_run(ScoopGcFreeRun **runs, size_t size,
                                         char **cursor, char **limit) {
    ScoopGcFreeRun **available = runs;
    while (*available != NULL && ((*available)->block->region->evacuation_source ||
                                  (size_t)(*available)->line_count * GC_LINE_SIZE < size)) {
        available = &(*available)->next;
    }
    ScoopGcFreeRun *run = *available;
    if (run == NULL) {
        return NULL;
    }
    *available = run->next;
    *cursor = (char *)block_base(run->block) + (size_t)run->first_line * GC_LINE_SIZE;
    *limit = *cursor + (size_t)run->line_count * GC_LINE_SIZE;
    ScoopGcBlockMeta *block = run->block;
    block->discard_pending = true;
    free(run);
    return block;
}

/* Full target preparation emits each block's runs together. Claim the whole
 * group so reservation and copying keep one writer for the target metadata. */
ScoopGcFreeRun *scoop_heap_take_free_run_group(size_t size) {
    ScoopGcFreeRun **group = &free_runs;
    while (*group != NULL) {
        ScoopGcBlockMeta *block = (*group)->block;
        ScoopGcFreeRun **end = group;
        bool fits = false;
        do {
            fits |= (size_t)(*end)->line_count * GC_LINE_SIZE >= size;
            end = &(*end)->next;
        } while (*end != NULL && (*end)->block == block);
        if (fits && !block->region->evacuation_source) {
            ScoopGcFreeRun *claimed = *group;
            *group = *end;
            *end = NULL;
            return claimed;
        }
        group = end;
    }
    return NULL;
}
