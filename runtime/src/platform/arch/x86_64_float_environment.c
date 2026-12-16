#include <stdlib.h>

#include "../../floating.h"

bool scoop_float_init_environment(void) {
#if defined(_WIN32)
    scoop_x87_reset(SCOOP_X87_DEFAULT_CONTROL);
#else
    if (fesetenv(FE_DFL_ENV) != 0)
        return false;
#endif
    /* Mask all SSE traps, round to nearest and retain all subnormal values. */
    _mm_setcsr(UINT32_C(0x1f80));
    return true;
}

uint64_t scoop_runtime_float_enter(ScoopX87Environment *saved) {
    uint64_t control = _mm_getcsr();
#if defined(_WIN32)
    __asm__ volatile("fnstenv %0" : "=m"(*saved) : : "memory");
#else
    if (fegetenv(saved) != 0)
        abort();
#endif
    if (!scoop_float_init_environment())
        abort();
    return control;
}

void scoop_runtime_float_leave(const ScoopX87Environment *saved, uint64_t control) {
#if defined(_WIN32)
    /* FLDENV waits for pending exceptions. Discard the callee's first. */
    __asm__ volatile("fnclex\n\tfldenv %0" : : "m"(*saved) : "memory");
#else
    if (fesetenv(saved) != 0)
        abort();
#endif
    _mm_setcsr((uint32_t)control);
}
