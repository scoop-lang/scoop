#ifndef SCOOP_RT_FLOATING_H
#define SCOOP_RT_FLOATING_H

#include <fenv.h>
#include <stdbool.h>
#include <stdint.h>

/* Private C ABI for targets without an inline guard and external callers. */
uint64_t scoop_runtime_float_enter(fenv_t *saved);
void scoop_runtime_float_leave(const fenv_t *saved, uint64_t control);

#if defined(SCOOP_DARWIN_AARCH64_FLOAT)
#include "platform/arch/darwin_aarch64_float.h"

static inline bool scoop_float_init_environment(void) {
    (void)scoop_float_enter();
    return true;
}

#else

typedef struct ScoopFloatEnvironment {
    fenv_t environment;
    uint64_t control;
} ScoopFloatEnvironment;

/* Establish Scoop's environment whenever native code returns to managed code. */
bool scoop_float_init_environment(void);

static inline ScoopFloatEnvironment scoop_float_enter(void) {
    ScoopFloatEnvironment saved;
    saved.control = scoop_runtime_float_enter(&saved.environment);
    return saved;
}

static inline void scoop_float_leave(ScoopFloatEnvironment saved) {
    scoop_runtime_float_leave(&saved.environment, saved.control);
}

#endif

#endif /* SCOOP_RT_FLOATING_H */
