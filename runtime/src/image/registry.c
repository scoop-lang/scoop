#include <stdlib.h>
#include <string.h>

#include "internal.h"

static ScoopImageRegistry *collect(const ScoopPlatformMetadataImages *loaded,
                                   const ScoopImageDescriptorV1 *const *images,
                                   uint64_t image_count, ScoopRootEntryView root) {
    ScoopImageRegistry *registry = scoop_metadata_allocate(1, sizeof *registry);
    registry->loaded = loaded;
    registry->root = root;
    scoop_image_order(registry, images, image_count);
    scoop_image_records(registry);
    return registry;
}

ScoopImageRegistry *scoop_image_extend(ScoopPlatformMetadataImages ranges, void *handle,
                                       const ScoopImageDescriptorV1 *const *images,
                                       size_t count, const ScoopImageRegistry *previous) {
    ScoopImageRegistry *registry = scoop_metadata_allocate(1, sizeof *registry);
    registry->previous = previous;
    registry->shared_runtime = true;
    registry->module_handle = handle;
    registry->module_ranges = ranges;
    registry->loaded = &registry->module_ranges;
    scoop_image_order(registry, images, count);
    scoop_image_records(registry);
    return registry;
}

static ScoopMetadataCheck root_check(const ScoopPlatformMetadataImages *loaded) {
    ScoopMetadataCheck check = {.loaded = loaded, .kind = "root"};
    if (loaded == NULL || loaded->ranges == NULL || loaded->range_count == 0)
        scoop_metadata_fatal(&check, "loaded image ranges are absent");
    return check;
}

ScoopImageRegistry *scoop_image_collect(const ScoopPlatformMetadataImages *loaded,
                                        const ScoopImageDescriptorV1 *const *images,
                                        uint64_t image_count,
                                        const ScoopRootEntryDescriptorV1 *root) {
    ScoopMetadataCheck check = root_check(loaded);
    scoop_metadata_prefix(&check, root, SCOOP_ROOT_ENTRY_DESCRIPTOR_MAGIC_V1, sizeof *root);
    if (scoop_digest_zero(&root->owner_cone_identity) ||
        scoop_digest_zero(&root->callable_id) || scoop_digest_zero(&root->gateway_callable_id))
        scoop_metadata_fatal(&check, "missing identity");
    return collect(
        loaded, images, image_count,
        (ScoopRootEntryView){root->owner_cone_identity, root->callable_id, root->failure_root});
}

ScoopImageRegistry *scoop_image_collect_native_app(
    const ScoopPlatformMetadataImages *loaded, const ScoopImageDescriptorV1 *const *images,
    uint64_t image_count, const ScoopNativeAppEntryDescriptorV1 *root) {
    ScoopMetadataCheck check = root_check(loaded);
    if (root == NULL)
        return collect(loaded, images, image_count, (ScoopRootEntryView){0});
    scoop_metadata_prefix(&check, root, SCOOP_NATIVE_APP_ENTRY_DESCRIPTOR_MAGIC_V1,
                          sizeof *root);
    if (scoop_digest_zero(&root->owner_cone_identity) ||
        scoop_digest_zero(&root->callable_id) || scoop_digest_zero(&root->gateway_callable_id))
        scoop_metadata_fatal(&check, "missing identity");
    return collect(
        loaded, images, image_count,
        (ScoopRootEntryView){root->owner_cone_identity, root->callable_id, root->failure_root});
}

void scoop_image_registry_dispose(ScoopImageRegistry *registry) {
    if (registry == NULL) {
        return;
    }
    for (size_t kind = 0; kind < SCOOP_RECORD_KIND_COUNT; kind++) {
        free(registry->tables[kind].entries);
        free(registry->tables[kind].addresses);
    }
    free(registry->images);
    free(registry->image_order);
    /* The extension owns the concatenated buffers built by include_module.
     * The initial platform image remains borrowed from startup. */
    free((void *)registry->module_ranges.ranges);
    free((void *)registry->module_ranges.code_ranges);
    free(registry->type_addresses);
    free(registry->type_ids);
    free(registry->callable_addresses);
    free(registry->immortal_addresses);
    free(registry->static_roots);
    free(registry->eager_units);
    free(registry->context_cells);
    scoop_metadata_scan_dispose(registry);
#ifndef SCOOP_EXPLICIT_FRAMES
    scoop_stackmap_dispose_index(&registry->stackmaps);
#endif
    free(registry);
}

bool scoop_records_same_owner(const ScoopRegisteredRecord *left,
                              const ScoopRegisteredRecord *right) {
    if (left->identity->linkage_kind != right->identity->linkage_kind) {
        return false;
    }
    if (left->identity->linkage_kind == SCOOP_REGISTRATION_LINKAGE_STRONG_V1) {
        return left->producer == right->producer;
    }
    return scoop_digest_equal(&left->identity->odr_group_id, &right->identity->odr_group_id);
}
