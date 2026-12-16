#ifndef SCOOP_RT_FLOATING_H
#define SCOOP_RT_FLOATING_H

#include <fenv.h>
#include <stdbool.h>
#include <stdint.h>

/* Private C ABI for the CRT paths of generated callbacks and runtime guards. */
uint64_t scoop_runtime_float_enter(fenv_t *saved);
void scoop_runtime_float_leave(const fenv_t *saved, uint64_t control);

#if defined(SCOOP_DARWIN_AARCH64_FLOAT)
#include "platform/arch/darwin_aarch64_float.h"

static inline bool scoop_float_reset(void) {
    ScoopFloatEnvironment discarded;
    scoop_float_enter(&discarded);
    return true;
}

#elif defined(SCOOP_X86_64_FLOAT)
#include "platform/arch/x86_64_float.h"

bool scoop_float_init_environment(void);

static inline bool scoop_float_reset(void) {
    if (!scoop_x87_is_default())
        return scoop_float_init_environment();
    (void)scoop_mxcsr_enter();
    return true;
}

#else

typedef struct ScoopFloatEnvironment {
    fenv_t environment;
    uint64_t control;
} ScoopFloatEnvironment;

/* Establish Scoop's environment whenever native code returns to managed code. */
bool scoop_float_init_environment(void);

static inline bool scoop_float_reset(void) { return scoop_float_init_environment(); }

static inline void scoop_float_enter(ScoopFloatEnvironment *saved) {
    saved->control = scoop_runtime_float_enter(&saved->environment);
}

static inline void scoop_float_leave(const ScoopFloatEnvironment *saved) {
    scoop_runtime_float_leave(&saved->environment, saved->control);
}

#endif

#endif /* SCOOP_RT_FLOATING_H */
