#ifndef SCOOP_DARWIN_AARCH64_FLOAT_H
#define SCOOP_DARWIN_AARCH64_FLOAT_H

#include <stdint.h>

/* Darwin's default environment has both registers clear. Save the full status
 * (including QC), not just the exception bits visible through fetestexcept. */
typedef struct ScoopFloatEnvironment {
    uint64_t status;
    uint64_t control;
} ScoopFloatEnvironment;

static inline __attribute__((always_inline)) ScoopFloatEnvironment scoop_float_enter(void) {
    ScoopFloatEnvironment saved;
    __asm__ volatile("mrs %0, fpcr" : "=r"(saved.control) : : "memory");
    __asm__ volatile("mrs %0, fpsr" : "=r"(saved.status) : : "memory");
    if (saved.status != 0)
        __asm__ volatile("msr fpsr, xzr" : : : "memory");
    if (saved.control != 0)
        __asm__ volatile("msr fpcr, xzr" : : : "memory");
    return saved;
}

static inline __attribute__((always_inline)) void scoop_float_leave(ScoopFloatEnvironment saved) {
    /* Even an initially clean FPSR may now contain sticky arithmetic flags. */
    uint64_t current;
    __asm__ volatile("mrs %0, fpcr" : "=r"(current) : : "memory");
    __asm__ volatile("msr fpsr, %0" : : "r"(saved.status) : "memory");
    if (current != saved.control)
        __asm__ volatile("msr fpcr, %0" : : "r"(saved.control) : "memory");
}

#endif /* SCOOP_DARWIN_AARCH64_FLOAT_H */
