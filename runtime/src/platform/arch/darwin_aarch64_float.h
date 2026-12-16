#ifndef SCOOP_DARWIN_AARCH64_FLOAT_H
#define SCOOP_DARWIN_AARCH64_FLOAT_H

#include <stdint.h>

/* Darwin's default environment has both registers clear. Save the full status
 * (including QC), not just the exception bits visible through fetestexcept. */
typedef struct ScoopFloatEnvironment {
    uint64_t status;
    uint64_t control;
} ScoopFloatEnvironment;

static inline __attribute__((always_inline)) void scoop_float_enter(ScoopFloatEnvironment *saved) {
    uint64_t control, status;
    __asm__ volatile("mrs %0, fpcr" : "=r"(control) : : "memory");
    __asm__ volatile("mrs %0, fpsr" : "=r"(status) : : "memory");
    if (status != 0)
        __asm__ volatile("msr fpsr, xzr" : : : "memory");
    if (control != 0)
        __asm__ volatile("msr fpcr, xzr" : : : "memory");
    *saved = (ScoopFloatEnvironment){.status = status, .control = control};
}

static inline __attribute__((always_inline)) void
scoop_float_leave(const ScoopFloatEnvironment *environment) {
    /* Load the pair together before the register access barriers. */
    const ScoopFloatEnvironment saved = *environment;
    /* Even an initially clean FPSR may now contain sticky arithmetic flags. */
    uint64_t current;
    __asm__ volatile("mrs %0, fpcr" : "=r"(current) : : "memory");
    __asm__ volatile("msr fpsr, %0" : : "r"(saved.status) : "memory");
    if (current != saved.control)
        __asm__ volatile("msr fpcr, %0" : : "r"(saved.control) : "memory");
}

#endif /* SCOOP_DARWIN_AARCH64_FLOAT_H */
