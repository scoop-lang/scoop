#include "../platform.h"

/* The linker bounds all static data in linear memory. WebAssembly function
 * pointers are table indices, never addresses in this range. */
extern unsigned char __global_base, __data_end;

static bool loaded_images(ScoopPlatformMetadataImages *images, ScoopPlatformError *error) {
    static const ScoopPlatformImageRange data = {
        .start = (uintptr_t)&__global_base,
        .end = (uintptr_t)&__data_end,
    };
    if (data.end <= data.start) {
        error->code = SCOOP_PLATFORM_METADATA_UNAVAILABLE;
        return false;
    }
    static ScoopPlatformCodeRange functions;
    uint32_t count;
    __asm__("table.size __indirect_function_table\nlocal.set %0" : "=r"(count));
    // Index zero is reserved for a null function pointer.
    functions = (ScoopPlatformCodeRange){.text_start = 1, .text_end = count};
    *images = (ScoopPlatformMetadataImages){
        .ranges = &data, .range_count = 1, .code_ranges = &functions, .code_range_count = 1};
    return true;
}

static void dispose_images(ScoopPlatformMetadataImages *images) {
    *images = (ScoopPlatformMetadataImages){0};
}

const ScoopMetadataImageOps scoop_static_metadata_image_ops = {loaded_images, dispose_images};
