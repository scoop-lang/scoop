#include "modules.h"

/* Each shared component defines its own image, including the core DSO.
 * Collect address ranges once per component, without scanning old tables. */
#include <stdlib.h>
#include <string.h>

static int compare_module_ranges(const void *left, const void *right) {
    uintptr_t a = ((const ScoopPlatformImageRange *)left)->start;
    uintptr_t b = ((const ScoopPlatformImageRange *)right)->start;
    return (a > b) - (a < b);
}

static void *extend_module_table(const void *old, size_t *count, const void *more,
                                 size_t length, size_t width) {
    if (length > SIZE_MAX / width - *count)
        scoop_startup_fatal("too many module ranges");
    unsigned char *data = realloc((void *)old, (*count + length) * width);
    if (data == NULL)
        scoop_startup_fatal("cannot allocate module ranges");
    memcpy(data + *count * width, more, length * width);
    *count += length;
    return data;
}

void scoop_startup_include_module(const ScoopMetadataImageOps *ops, ScoopPlatformMetadataImages *all,
                           const void *address) {
    if (scoop_image_range_contains(all, address, 1, 1))
        return;
    ScoopPlatformMetadataImages extra = {0};
    if (ops->image_at == NULL || !ops->image_at(address, &extra))
        scoop_startup_fatal("cannot locate Scoop module");
    all->ranges = extend_module_table(all->ranges, &all->range_count, extra.ranges,
                                      extra.range_count, sizeof *all->ranges);
    all->code_ranges = extend_module_table(all->code_ranges, &all->code_range_count,
                                           extra.code_ranges, extra.code_range_count,
                                           sizeof *all->code_ranges);
    ops->dispose_images(&extra);
    qsort((void *)all->ranges, all->range_count, sizeof *all->ranges, compare_module_ranges);
}

bool scoop_startup_collect_modules(const ScoopMetadataImageOps *ops,
                                          ScoopPlatformMetadataImages *all,
                                          const ScoopImageDescriptorV1 *const *images,
                                          uint64_t count) {
    if (ops->image_at == NULL || images == NULL || scoop_image_range_contains(all, images, 1, 1))
        return false;
    scoop_startup_include_module(ops, all, images);
    if (count > SIZE_MAX / sizeof *images ||
        !scoop_image_range_contains(all, images, count * sizeof *images, _Alignof(void *)))
        scoop_startup_fatal("invalid startup image array");
    for (uint64_t i = 0; i < count; ++i) {
        const ScoopImageDescriptorV1 *image = images[i];
        scoop_startup_include_module(ops, all, image);
        if (!scoop_image_range_contains(all, image, sizeof *image, _Alignof(ScoopImageDescriptorV1)))
            scoop_startup_fatal("invalid module image");
    }
    return true;
}
