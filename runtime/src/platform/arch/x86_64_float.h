#ifndef SCOOP_X86_64_FLOAT_H
#define SCOOP_X86_64_FLOAT_H

#include <fenv.h>
#include <stdbool.h>
#include <stdint.h>
#include <xmmintrin.h>

typedef struct ScoopFloatEnvironment {
    fenv_t environment;
    uint32_t mxcsr;
    bool default_x87;
} ScoopFloatEnvironment;

/* Use non-waiting reads: the caller can have pending x87 exceptions.
 * Unlike FNSTENV, neither of these changes the exception masks. */
static inline __attribute__((always_inline)) bool scoop_x87_is_default(void) {
#if defined(_WIN32)
    const uint16_t default_control = 0x027f; /* Win64 uses double precision. */
#else
    const uint16_t default_control = 0x037f; /* System V uses extended precision. */
#endif
    uint16_t control, status;
    __asm__ volatile("fnstcw %0" : "=m"(control) : : "memory");
    __asm__ volatile("fnstsw %0" : "=a"(status) : : "memory");
    return control == default_control && status == 0;
}

static inline __attribute__((always_inline)) uint32_t scoop_mxcsr_enter(void) {
    uint32_t saved = _mm_getcsr();
    if (saved != UINT32_C(0x1f80))
        _mm_setcsr(UINT32_C(0x1f80));
    return saved;
}

static inline __attribute__((always_inline)) void scoop_float_enter(ScoopFloatEnvironment *saved) {
    saved->default_x87 = scoop_x87_is_default();
    if (saved->default_x87)
        saved->mxcsr = scoop_mxcsr_enter();
    else
        saved->mxcsr = (uint32_t)scoop_runtime_float_enter(&saved->environment);
}

static inline __attribute__((always_inline)) void
scoop_float_leave(const ScoopFloatEnvironment *saved) {
    if (!saved->default_x87) {
        scoop_runtime_float_leave(&saved->environment, saved->mxcsr);
    } else if (!scoop_x87_is_default()) {
        /* The body changed x87. Restore the known entry state through the CRT. */
        scoop_runtime_float_leave(FE_DFL_ENV, saved->mxcsr);
    } else {
        /* Arithmetic may set sticky flags even if MXCSR was clean on entry. */
        _mm_setcsr(saved->mxcsr);
    }
}

#endif /* SCOOP_X86_64_FLOAT_H */
