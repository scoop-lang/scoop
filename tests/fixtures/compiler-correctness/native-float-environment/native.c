#include "../../language/callback/threading.h"
#include <assert.h>
#include <fenv.h>
#include <stdint.h>
#include <string.h>
#if defined(__x86_64__)
#include <xmmintrin.h>
#endif

typedef struct Environment {
    uint64_t control, status;
} Environment;
typedef double (*Callback)(double, double, void *);

static Environment environment(void) {
    Environment result;
#if defined(__aarch64__)
    __asm__ volatile("mrs %0, fpcr" : "=r"(result.control));
    __asm__ volatile("mrs %0, fpsr" : "=r"(result.status));
#elif defined(__x86_64__)
    uint16_t control, status;
    __asm__ volatile("fnstcw %0" : "=m"(control));
    __asm__ volatile("fnstsw %0" : "=m"(status));
    result.control = (uint64_t)control << 32 | _mm_getcsr();
    result.status = status;
#else
#error Unsupported fixture architecture
#endif
    return result;
}

static void host_environment(int32_t flavor) {
    assert(fesetenv(FE_DFL_ENV) == 0);
    assert(fesetround(flavor == 0 ? FE_UPWARD : FE_TOWARDZERO) == 0);
    assert(feraiseexcept(FE_INVALID | FE_INEXACT) == 0);
#if defined(__aarch64__)
    uint64_t control = environment().control | (UINT64_C(3) << 24) | (UINT64_C(1) << 10);
    __asm__ volatile("msr fpcr, %0" : : "r"(control));
#else
#if defined(_WIN32)
    /* UCRT can leave x87 untouched. Test a sticky flag with both custom and default control. */
    uint16_t control = flavor == 0 ? 0x067f : 0x027f;
    __asm__ volatile("fninit\n\tfldcw %0\n\tfldz\n\tfldz\n\tfdivp\n\tfstp %%st(0)"
                     :
                     : "m"(control)
                     : "memory", "st", "st(1)");
    assert(environment().status == 1);
#endif
    _mm_setcsr((_mm_getcsr() | UINT32_C(0x8040)) & ~UINT32_C(0x400));
#endif
}

static void expect_environment(Environment saved) {
    Environment current = environment();
    assert(current.control == saved.control && current.status == saved.status);
}

void fp_expect_managed(void) {
    assert(fegetround() == FE_TONEAREST);
#if defined(__aarch64__)
    assert(environment().control == 0);
#if defined(__APPLE__)
    assert((environment().status & (__fpsr_saturation | FE_INVALID)) == 0);
#endif
#else
    assert((_mm_getcsr() & UINT32_C(0xffc0)) == UINT32_C(0x1f80));
    assert((_mm_getcsr() & UINT32_C(1)) == 0);
#if defined(_WIN32)
    assert((environment().control >> 32) == 0x027f);
    assert(environment().status == 0);
#else
    assert((environment().control >> 32 & UINT64_C(0x3f)) == UINT64_C(0x3f));
#endif
#endif
}

void fp_pollute(void) { host_environment(0); }
void (*fp_polluter(void))(void) { return fp_pollute; }

void fp_static(double (*callback)(double, double)) {
    /* A half-ulp add raises inexact. It must not leak to a clean host. */
    assert(fesetenv(FE_DFL_ENV) == 0);
#if defined(_WIN32) && defined(__x86_64__)
    /* MinGW's CRT default can differ from the Win64 thread default. */
    uint16_t standard = 0x027f;
    __asm__ volatile("fninit\n\tfldcw %0" : : "m"(standard) : "memory");
#endif
    Environment clean = environment();
    assert(callback(1.0, 0x1p-53) == 1.0);
    expect_environment(clean);
#if defined(__APPLE__) && defined(__aarch64__)
    /* Status can be dirty even with the default control register. */
    fenv_t sticky = {__fpsr_saturation | FE_INVALID, 0};
    assert(fesetenv(&sticky) == 0);
    Environment dirty = environment();
    assert(callback(1.0, 0x1p-53) == 1.0);
    expect_environment(dirty);
#elif defined(__x86_64__)
    /* x87 stays at its default while SSE uses FTZ, DAZ, rounding and a sticky flag. */
    _mm_setcsr(UINT32_C(0xbfc1));
    Environment dirty = environment();
    assert(callback(1.0, 0x1p-53) == 1.0);
    expect_environment(dirty);
    /* Toggle between double and extended precision on either x86-64 ABI. */
    uint16_t control = (uint16_t)(clean.control >> 32) ^ 0x0100;
    __asm__ volatile("fldcw %0" : : "m"(control));
    _mm_setcsr(UINT32_C(0x1f80));
    Environment precision = environment();
    assert(callback(1.0, 0x1p-53) == 1.0);
    expect_environment(precision);
#endif
    host_environment(0);
    Environment saved = environment();
    assert(callback(1.0, 0x1p-53) == 1.0);
    expect_environment(saved);
    double subnormal = callback(0x1p-1074, 0.0);
    uint64_t bits;
    memcpy(&bits, &subnormal, sizeof bits);
    assert(bits == 1);
    expect_environment(saved);
}

double fp_call(Callback callback, void *context, int32_t flavor, int32_t fails) {
    host_environment(flavor);
    Environment saved = environment();
    double result = callback(1.0, 0x1p-53, context);
    expect_environment(saved);
    assert(result == (fails ? 0.0 : 1.0));
    return result;
}

typedef struct Invocation {
    Callback callback;
    void *context;
    int32_t fails;
} Invocation;
static M13ThreadResult M13_THREAD_CALL invoke_thread(void *argument) {
    Invocation *invocation = argument;
    fp_call(invocation->callback, invocation->context, 1, invocation->fails);
    return 0;
}

void fp_foreign(Callback callback, void *context, int32_t fails) {
    Invocation invocation = {callback, context, fails};
    M13Thread thread;
    assert(m13_thread_create(&thread, invoke_thread, &invocation) == 0);
    assert(m13_thread_join(thread) == 0);
}
