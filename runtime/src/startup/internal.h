#ifndef SCOOP_RT_STARTUP_INTERNAL_H
#define SCOOP_RT_STARTUP_INTERNAL_H

#include "../startup.h"
#include "../image/registry.h"

typedef struct ScoopStartupImages {
    ScoopPlatformMetadataImages ranges;
    bool shared_runtime;
} ScoopStartupImages;

const ScoopStartupImages *scoop_startup_open_images(const ScoopImageDescriptorV1 *const *images,
                                                    uint64_t count);
void scoop_startup_close_images(ScoopImageRegistry *registry);

void scoop_startup_begin(bool host, uint32_t enable_stack_trace);
void scoop_startup_runtime(const ScoopImageRegistry *registry);
int32_t scoop_startup_claim_modules(bool *first);
void scoop_startup_finish_modules(bool first, bool published, bool success);

uint32_t scoop_startup_call_gateway(uint32_t (*gateway)(void));
uint32_t scoop_startup_call_root(ScoopRootEntryGatewayFnV1 gateway, int32_t argc,
                                 const char *const *argv, int32_t *out_exit_code);
uint32_t scoop_startup_call_native_app(ScoopNativeAppEntryGatewayFnV1 gateway, const void *host_api,
                                       void *out_app_api);
ScoopAppError scoop_startup_copy_failure(const ScoopStaticStorageDescriptorV1 *failure,
                                         const ScoopInitializationUnitDescriptorV1 *unit);
_Noreturn void scoop_startup_fatal(const char *message);
_Noreturn void scoop_startup_report_failure(const ScoopStaticStorageDescriptorV1 *failure,
                                            const ScoopInitializationUnitDescriptorV1 *unit);

#endif
