#ifndef SCOOP_X86_64_FLOAT_H
#define SCOOP_X86_64_FLOAT_H

#include <stdbool.h>
#include <stdint.h>
#include <xmmintrin.h>

#if defined(_WIN32)
/* Win64 CRTs disagree on x87 handling. Use the 28-byte FNSTENV image. */
typedef struct ScoopX87Environment {
    uint32_t words[7];
} ScoopX87Environment;
#define SCOOP_X87_DEFAULT_CONTROL 0x027f
#else
#include <fenv.h>
typedef fenv_t ScoopX87Environment;
#define SCOOP_X87_DEFAULT_CONTROL 0x037f
#endif

uint64_t scoop_runtime_float_enter(ScoopX87Environment *saved);
void scoop_runtime_float_leave(const ScoopX87Environment *saved, uint64_t control);

typedef struct ScoopFloatEnvironment {
    ScoopX87Environment environment;
    uint32_t mxcsr;
    uint16_t x87_control;
    bool clean_x87;
} ScoopFloatEnvironment;

/* Use non-waiting reads: the caller can have pending x87 exceptions.
 * Unlike FNSTENV, neither of these changes the exception masks. */
static inline __attribute__((always_inline)) bool scoop_x87_is_clean(uint16_t *control) {
    uint16_t status;
    __asm__ volatile("fnstcw %0" : "=m"(*control) : : "memory");
    __asm__ volatile("fnstsw %0" : "=a"(status) : : "memory");
#if defined(_WIN32)
    return status == 0;
#else
    return status == 0 && *control == SCOOP_X87_DEFAULT_CONTROL;
#endif
}

#if defined(_WIN32)
static inline __attribute__((always_inline)) void scoop_x87_set_control(uint16_t control) {
    __asm__ volatile("fldcw %0" : : "m"(control) : "memory");
}

static inline __attribute__((always_inline)) void scoop_x87_reset(uint16_t control) {
    /* FNINIT clears pending exceptions but selects extended precision. */
    __asm__ volatile("fninit" : : : "memory");
    scoop_x87_set_control(control);
}
#endif

static inline __attribute__((always_inline)) bool scoop_x87_enter(uint16_t *control) {
    bool clean = scoop_x87_is_clean(control);
#if defined(_WIN32)
    /* MinGW may start with extended precision even on an otherwise clean thread. */
    if (clean && *control != SCOOP_X87_DEFAULT_CONTROL)
        scoop_x87_set_control(SCOOP_X87_DEFAULT_CONTROL);
#endif
    return clean;
}

static inline __attribute__((always_inline)) uint32_t scoop_mxcsr_enter(void) {
    uint32_t saved = _mm_getcsr();
    if (saved != UINT32_C(0x1f80))
        _mm_setcsr(UINT32_C(0x1f80));
    return saved;
}

static inline __attribute__((always_inline)) void scoop_float_enter(ScoopFloatEnvironment *saved) {
    saved->clean_x87 = scoop_x87_enter(&saved->x87_control);
    if (saved->clean_x87)
        saved->mxcsr = scoop_mxcsr_enter();
    else
        saved->mxcsr = (uint32_t)scoop_runtime_float_enter(&saved->environment);
}

static inline __attribute__((always_inline)) void
scoop_float_leave(const ScoopFloatEnvironment *saved) {
    if (!saved->clean_x87) {
        scoop_runtime_float_leave(&saved->environment, saved->mxcsr);
        return;
    }
    uint16_t current;
#if defined(_WIN32)
    if (!scoop_x87_is_clean(&current))
        scoop_x87_reset(saved->x87_control);
    else if (current != saved->x87_control)
        scoop_x87_set_control(saved->x87_control);
#else
    if (!scoop_x87_is_clean(&current)) {
        scoop_runtime_float_leave(FE_DFL_ENV, saved->mxcsr);
        return;
    }
#endif
    /* Arithmetic may set sticky flags even if MXCSR was clean on entry. */
    _mm_setcsr(saved->mxcsr);
}

#endif /* SCOOP_X86_64_FLOAT_H */
