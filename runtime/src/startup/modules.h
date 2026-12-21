#ifndef SCOOP_STARTUP_MODULES_H
#define SCOOP_STARTUP_MODULES_H

#include "internal.h"

void scoop_startup_include_module(const ScoopMetadataImageOps *ops, ScoopPlatformMetadataImages *all,
                                  const void *address);
bool scoop_startup_collect_modules(const ScoopMetadataImageOps *ops, ScoopPlatformMetadataImages *all,
                                   const ScoopImageDescriptorV1 *const *images, uint64_t count);

#endif
