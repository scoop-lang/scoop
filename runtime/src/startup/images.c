#include "internal.h"
#ifdef SCOOP_RUNTIME_MODULES
#include "modules.h"
#endif

/* The first registry borrows its ranges for the lifetime of the program. */
static ScoopStartupImages initial;

static const ScoopPlatformBundle *require_platform(void) {
    const ScoopPlatformBundle *bundle = scoop_platform_bundle();
    if (bundle == NULL || bundle->metadata_images == NULL || bundle->mapping == NULL ||
        bundle->metadata_images->loaded_images == NULL ||
        bundle->metadata_images->dispose_images == NULL ||
        bundle->mapping->reserve_read_write == NULL || bundle->mapping->page_size == NULL ||
#ifndef SCOOP_EXPLICIT_FRAMES
        bundle->managed_frames == NULL ||
        bundle->managed_frames->validate_record == NULL ||
        bundle->managed_frames->frame_from_anchor == NULL ||
        bundle->managed_frames->resolve_root == NULL ||
        bundle->managed_frames->next_frame == NULL ||
#endif
        bundle->mapping->protect_none == NULL || bundle->mapping->release_mapping == NULL ||
        bundle->mapping->discard_pages == NULL) {
        scoop_startup_fatal("selected platform bundle is incomplete");
    }
    return bundle;
}

const ScoopStartupImages *scoop_startup_open_images(const ScoopImageDescriptorV1 *const *images,
                                                    uint64_t count) {
    const ScoopMetadataImageOps *ops = require_platform()->metadata_images;
    ScoopPlatformError error = {0};
    if (!ops->loaded_images(&initial.ranges, &error)) {
        scoop_startup_fatal(scoop_platform_error_message(error.code));
    }
#ifdef SCOOP_RUNTIME_MODULES
    initial.shared_runtime = scoop_startup_collect_modules(ops, &initial.ranges, images, count);
#else
    (void)images;
    (void)count;
#endif
    return &initial;
}

void scoop_startup_close_images(ScoopImageRegistry *registry) {
    const ScoopImageRegistry *head = scoop_image_current();
    scoop_image_unpublish();
    while (head != registry) {
        const ScoopImageRegistry *previous = head->previous;
        scoop_image_registry_dispose((ScoopImageRegistry *)head);
        head = previous;
    }
    scoop_image_registry_dispose(registry);
    scoop_platform_bundle()->metadata_images->dispose_images(&initial.ranges);
}
