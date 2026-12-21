#ifndef SCOOP_PLATFORM_H
#define SCOOP_PLATFORM_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "../gc_binding/stackmap.h"

/* Platform-neutral runtime capabilities. Generic runtime modules include
 * only this header; target-specific headers stay below platform/. */

typedef struct ScoopPlatformStackBounds {
    const char *low;
    const char *high;
} ScoopPlatformStackBounds;

typedef struct ScoopPlatformImageRange {
    uintptr_t start;
    uintptr_t end;
} ScoopPlatformImageRange;

typedef struct ScoopPlatformCodeRange {
    uintptr_t text_start, text_end;
} ScoopPlatformCodeRange;

typedef struct ScoopPlatformMetadataImages {
    const ScoopPlatformCodeRange *code_ranges;
    size_t code_range_count;
    const ScoopPlatformImageRange *ranges;
    size_t range_count;
} ScoopPlatformMetadataImages;

bool scoop_image_code_range_contains(const ScoopPlatformMetadataImages *images,
                                      uintptr_t entry, uintptr_t pc);
bool scoop_image_range_contains(const ScoopPlatformMetadataImages *images, const void *pointer,
                                uint64_t size, uint64_t alignment);

typedef struct ScoopManagedAnchor {
    uintptr_t return_pc;
    uintptr_t stack_pointer;
    uintptr_t frame_pointer;
    struct ScoopManagedAnchor *previous;
} ScoopManagedAnchor;

typedef struct ScoopManagedFrame {
    uintptr_t return_pc;
    uintptr_t stack_pointer;
    uintptr_t frame_pointer;
    const ScoopGcPcEntry *record;
} ScoopManagedFrame;

typedef enum ScoopPlatformErrorCode {
    SCOOP_PLATFORM_OK = 0,
    SCOOP_PLATFORM_METADATA_UNAVAILABLE,
    SCOOP_PLATFORM_INVALID_STACK_BOUNDS,
    SCOOP_PLATFORM_INVALID_ANCHOR,
    SCOOP_PLATFORM_INVALID_FRAME,
    SCOOP_PLATFORM_UNSUPPORTED_ROOT_LOCATION,
    SCOOP_PLATFORM_ROOT_OUTSIDE_FRAME,
    SCOOP_PLATFORM_VM_OPERATION_FAILED,
} ScoopPlatformErrorCode;

typedef struct ScoopPlatformError {
    ScoopPlatformErrorCode code;
    uint64_t safepoint_id;
    uint32_t root_index;
} ScoopPlatformError;

typedef struct ScoopMetadataImageOps {
    bool (*loaded_images)(ScoopPlatformMetadataImages *images, ScoopPlatformError *error);
    void (*dispose_images)(ScoopPlatformMetadataImages *images);
    bool (*image_at)(const void *anchor, ScoopPlatformMetadataImages *images);
} ScoopMetadataImageOps;

typedef struct ScoopThreadVmOps {
    bool (*stack_bounds)(ScoopPlatformStackBounds *bounds, ScoopPlatformError *error);
    /* Return an aligned, committed range; release_mapping frees it as a whole. */
    bool (*reserve_read_write)(size_t size, size_t alignment, void **mapping,
                               ScoopPlatformError *error);
    size_t (*page_size)(void);
    /* Count available physical cores up to the positive limit. */
    size_t (*physical_processor_count)(size_t limit);
    bool (*protect_none)(void *base, size_t size, ScoopPlatformError *error);
    bool (*release_mapping)(void *base, size_t size, ScoopPlatformError *error);
    bool (*discard_pages)(void *base, size_t size, ScoopPlatformError *error);
    void (*resident_memory)(uint64_t *current_bytes, uint64_t *peak_bytes);
} ScoopThreadVmOps;

typedef struct ScoopManagedFrameOps {
    bool (*validate_record)(const ScoopGcPcEntry *record, ScoopPlatformError *error);
    bool (*frame_from_anchor)(const ScoopManagedAnchor *anchor, const ScoopGcPcEntry *record,
                              ScoopPlatformStackBounds bounds, ScoopManagedFrame *frame,
                              ScoopPlatformError *error);
    bool (*resolve_root)(const ScoopManagedFrame *frame, uint32_t root_index, void ***slot,
                         ScoopPlatformError *error);
    bool (*next_frame)(const ScoopManagedFrame *frame, uintptr_t managed_boundary,
                       ScoopPlatformStackBounds bounds, uintptr_t *return_pc,
                       uintptr_t *stack_pointer, uintptr_t *frame_pointer, bool *has_next,
                       ScoopPlatformError *error);
} ScoopManagedFrameOps;

typedef struct ScoopPlatformBundle {
    const ScoopMetadataImageOps *metadata_images;
    const ScoopThreadVmOps *thread_vm;
    const ScoopManagedFrameOps *managed_frames;
} ScoopPlatformBundle;

/* The selected target profile supplies exactly one complete immutable
 * bundle. Generic runtime code must not select components with host macros. */
const ScoopPlatformBundle *scoop_platform_bundle(void);
const char *scoop_platform_error_message(ScoopPlatformErrorCode code);

/* Convenience wrapper retained for thread registration. It still dispatches
 * through the selected bundle and treats an incomplete platform as fatal. */
ScoopPlatformStackBounds scoop_platform_stack_bounds(void);

#endif /* SCOOP_PLATFORM_H */
