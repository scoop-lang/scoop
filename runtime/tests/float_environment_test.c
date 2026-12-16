#include <assert.h>
#include <fenv.h>
#include <pthread.h>
#include <stdio.h>
#if defined(__x86_64__)
#include <xmmintrin.h>
#endif

#include "../src/managed_entries.h"
#include "../src/startup/internal.h"
#include "../src/thread.h"
#include "platform/image_fixture.h"

static void host_environment(int rounding) {
    assert(fesetenv(FE_DFL_ENV) == 0);
    assert(fesetround(rounding) == 0);
    assert(feraiseexcept(FE_INVALID | FE_INEXACT) == 0);
}

static void expect_host(int rounding) {
    assert(fegetround() == rounding);
    assert(fetestexcept(FE_ALL_EXCEPT) == (FE_INVALID | FE_INEXACT));
}

static void expect_managed(void) {
    assert(fegetround() == FE_TONEAREST);
    assert(fetestexcept(FE_ALL_EXCEPT) == 0);
}

#if defined(__APPLE__) && defined(__aarch64__)
static void expect_registers(fenv_t expected) {
    fenv_t actual;
    assert(fegetenv(&actual) == 0);
    assert(actual.__fpsr == expected.__fpsr && actual.__fpcr == expected.__fpcr);
}

static void test_float_leaves(void) {
    const fenv_t states[] = {
        {0, 0},
        {FE_INEXACT, 0},
        {0, FE_DOWNWARD},
        {__fpsr_saturation | FE_FLUSHTOZERO, FE_UPWARD | __fpcr_flush_to_zero},
    };
    for (size_t i = 0; i < sizeof states / sizeof states[0]; ++i) {
        assert(fesetenv(&states[i]) == 0);
        fenv_t saved;
        uint64_t control = scoop_runtime_float_enter(&saved);
        assert(control == states[i].__fpcr && saved.__fpcr == control);
        assert(saved.__fpsr == states[i].__fpsr);
        expect_registers(*FE_DFL_ENV);
        /* Simulate changes to both registers, even when the caller was clean. */
        host_environment(FE_TOWARDZERO);
        scoop_runtime_float_leave(&saved, control);
        expect_registers(states[i]);
    }
}
#endif

#if defined(__x86_64__)
static uint16_t x87_control(void) {
    uint16_t control;
    __asm__ volatile("fnstcw %0" : "=m"(control));
    return control;
}

static uint16_t x87_exceptions(void) {
    uint16_t status;
    __asm__ volatile("fnstsw %0" : "=a"(status));
    return status & 0x3f;
}

static void test_x86_float_guard(void) {
    assert(fesetenv(FE_DFL_ENV) == 0);
    uint16_t standard = x87_control();
    /* Only SSE is dirty. The nested entry has a different x87 control word. */
    uint32_t mxcsr = UINT32_C(0xbfc1);
    _mm_setcsr(mxcsr);
    ScoopFloatEnvironment outer;
    scoop_float_enter(&outer);
    assert(_mm_getcsr() == 0x1f80 && x87_control() == standard);
    uint16_t custom = (standard & ~0x0300) | 0x0600;
    __asm__ volatile("fldcw %0" : : "m"(custom));
    ScoopFloatEnvironment inner;
    scoop_float_enter(&inner);
    assert(x87_control() == standard && _mm_getcsr() == 0x1f80);
    _mm_setcsr(0x1fa0);
    scoop_float_leave(&inner);
    assert(x87_control() == custom && _mm_getcsr() == 0x1f80);
    scoop_float_leave(&outer);
    assert(x87_control() == standard && _mm_getcsr() == mxcsr);
    assert(scoop_float_reset());
    assert(_mm_getcsr() == 0x1f80);

    /* 0/0 on the x87 stack raises invalid without touching MXCSR. */
    __asm__ volatile("fldz; fldz; fdivp; fstp %%st(0)" : : : "st", "st(1)");
    assert(x87_exceptions() == 1 && _mm_getcsr() == 0x1f80);
    ScoopFloatEnvironment sticky;
    scoop_float_enter(&sticky);
    assert(x87_exceptions() == 0 && _mm_getcsr() == 0x1f80);
    scoop_float_leave(&sticky);
    assert(x87_exceptions() == 1 && _mm_getcsr() == 0x1f80);
    assert(scoop_float_reset());
    assert(x87_exceptions() == 0 && x87_control() == standard);
}
#endif

static uint32_t gateway_status;

static uint32_t gateway(void) {
    expect_managed();
    _Alignas(16) uintptr_t frames[2][4] = {{0}};
    frames[1][2] = (uintptr_t)scoop_thread_current_required()->managed_stack_boundary;
    frames[0][2] = (uintptr_t)frames[1];
    scoop_rt_safepoint_impl(0x1010, (uintptr_t)frames[1], (uintptr_t)&frames[1][2]);

    ScoopCallerRootFrame roots[2];
    ScoopThreadTransition transitions[2];
    ScoopCallbackThreadEntry callback = {0};
    scoop_rt_push_caller_roots(&roots[0], NULL, 0);
    scoop_rt_enter_native_safe_impl(&transitions[0], (uintptr_t)frames[1], 0x1010,
                                    (uintptr_t)frames[1], (uintptr_t)&frames[1][2]);
    host_environment(FE_UPWARD);
    scoop_thread_enter_callback(&callback, NULL, frames[1]);
    expect_managed();
    scoop_rt_push_caller_roots(&roots[1], NULL, 0);
    scoop_rt_enter_native_borrowed_impl(&transitions[1], (uintptr_t)frames[0], 0x1010,
                                        (uintptr_t)frames[0], (uintptr_t)&frames[0][2]);
    host_environment(FE_TOWARDZERO);
    scoop_rt_leave_native_borrowed(&transitions[1]);
    expect_managed();
    scoop_rt_pop_caller_roots(&roots[1]);
    scoop_thread_leave_callback(&callback);
    expect_host(FE_UPWARD);
    scoop_rt_leave_native_safe(&transitions[0]);
    expect_managed();
    scoop_rt_pop_caller_roots(&roots[0]);
    /* The exit must check the live control word, even if the host's was zero. */
    host_environment(FE_UPWARD);
    return gateway_status;
}

static void *foreign_thread(void *unused) {
    (void)unused;
    host_environment(FE_TOWARDZERO);
    assert(scoop_rt_attach_foreign_thread());
    expect_host(FE_TOWARDZERO);
    assert(scoop_startup_call_gateway(gateway) == gateway_status);
    expect_host(FE_TOWARDZERO);
    scoop_rt_detach_foreign_thread();
    expect_host(FE_TOWARDZERO);
    return NULL;
}

int main(void) {
#if defined(__APPLE__) && defined(__aarch64__)
    test_float_leaves();
#elif defined(__x86_64__)
    test_x86_float_guard();
#endif
    host_environment(FE_DOWNWARD);
    scoop_thread_runtime_init();
    scoop_test_image_init(NULL, 0, NULL, 0, NULL, 0);
    scoop_thread_attach_main();
    expect_host(FE_DOWNWARD);
    for (gateway_status = 0; gateway_status != 2; ++gateway_status) {
        assert(fesetenv(FE_DFL_ENV) == 0);
        assert(scoop_startup_call_gateway(gateway) == gateway_status);
        expect_managed();
        host_environment(FE_DOWNWARD);
        assert(scoop_startup_call_gateway(gateway) == gateway_status);
        expect_host(FE_DOWNWARD);
        pthread_t thread;
        assert(pthread_create(&thread, NULL, foreign_thread, NULL) == 0);
        assert(pthread_join(thread, NULL) == 0);
    }
    scoop_thread_prepare_shutdown();
    scoop_thread_detach_main();
    scoop_thread_runtime_finish_shutdown();
    expect_host(FE_DOWNWARD);
    puts("floating environment gateway and transition tests passed");
}
