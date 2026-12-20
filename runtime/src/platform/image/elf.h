#ifndef SCOOP_PLATFORM_IMAGE_ELF_H
#define SCOOP_PLATFORM_IMAGE_ELF_H

#include <elf.h>

#include "../platform.h"

#if UINTPTR_MAX == UINT64_MAX
typedef Elf64_Phdr ScoopElfPhdr;
#else
typedef Elf32_Phdr ScoopElfPhdr;
#endif

typedef struct ScoopElfLoadedImageView {
    uintptr_t load_bias;
    const ScoopElfPhdr *program_headers;
    size_t program_header_count;
} ScoopElfLoadedImageView;

static inline bool scoop_elf_loaded_segment_range(const ScoopElfLoadedImageView *view,
                                                  const ScoopElfPhdr *header, uintptr_t *start,
                                                  uintptr_t *end) {
    if (view == NULL || header == NULL || start == NULL || end == NULL ||
        header->p_vaddr > UINTPTR_MAX - view->load_bias) {
        return false;
    }
    *start = view->load_bias + (uintptr_t)header->p_vaddr;
    if (header->p_memsz > UINTPTR_MAX - *start) {
        return false;
    }
    *end = *start + (uintptr_t)header->p_memsz;
    return true;
}

bool scoop_elf_metadata_images_from_view(const ScoopElfLoadedImageView *view,
                                         ScoopPlatformMetadataImages *images);
void scoop_elf_dispose_metadata_images(ScoopPlatformMetadataImages *images);

#endif /* SCOOP_PLATFORM_IMAGE_ELF_H */
