#ifndef SCOOP_RT_CALLBACK_H
#define SCOOP_RT_CALLBACK_H

#include <stdint.h>

typedef struct ScoopCallbackShutdownCounts {
    uint64_t active;
    uint64_t owned_tokens;
} ScoopCallbackShutdownCounts;

void scoop_runtime_callback_bind_export(void *context);
void scoop_callback_publish_exports(void);
void scoop_callback_discard_exports(void);
ScoopCallbackShutdownCounts scoop_callback_prepare_shutdown(void);

#endif
