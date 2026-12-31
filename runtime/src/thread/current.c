#define _POSIX_C_SOURCE 200809L
#include "internal.h"
#include "../gc/mutator.h"

static SCOOP_THREAD_LOCAL ScoopThreadState *bound_thread;
SCOOP_THREAD_LOCAL ScoopPollState *scoop_rt_poll_state;
SCOOP_THREAD_LOCAL struct ScoopTaskContext **scoop_rt_context_slot;

#ifdef _WIN32
ScoopAllocationContext *scoop_rt_get_allocation_context(void) {
    return scoop_rt_allocation_context;
}
ScoopPollState *scoop_rt_get_poll_state(void) { return scoop_rt_poll_state; }
struct ScoopTaskContext **scoop_rt_get_context_slot(void) { return scoop_rt_context_slot; }
#endif

void scoop_thread_bind(ScoopThreadState *state) {
    bound_thread = state;
    scoop_gc_mutator_bind(state->mutator);
    scoop_rt_poll_state = &state->poll;
    scoop_rt_context_slot = &state->current_task_context;
}

void scoop_thread_unbind(ScoopThreadState *state) {
    if (bound_thread == state) {
        bound_thread = NULL;
        scoop_rt_poll_state = NULL;
        scoop_rt_context_slot = NULL;
    }
}

ScoopThreadState *scoop_thread_current(void) { return bound_thread; }

ScoopThreadState *scoop_thread_current_required(void) {
    ScoopThreadState *state = bound_thread;
    if (state == NULL) {
        scoop_thread_fatal("unattached thread entered the Scoop runtime");
    }
    return state;
}

ScoopThreadState *scoop_thread_require_managed(void) {
    ScoopThreadState *state = scoop_thread_current_required();
    if (atomic_load_explicit(&state->poll.mode, memory_order_acquire) != SCOOP_THREAD_MANAGED ||
        state->managed_depth == 0) {
        scoop_thread_fatal("thread entered managed code from a non-managed state");
    }
    return state;
}

void scoop_thread_ensure_stack_range(ScoopThreadState *state, uintptr_t low, uintptr_t high) {
    if (low <= high && low >= (uintptr_t)state->stack_low && high <= (uintptr_t)state->stack_high) {
        return;
    }
    /* Only the owner queries its stack, while active or after winning the
     * native-to-managed handshake. Parked snapshots are never rewritten. */
    ScoopPlatformStackBounds bounds = scoop_platform_stack_bounds();
    if (low > high || low < (uintptr_t)bounds.low || high > (uintptr_t)bounds.high ||
        (uintptr_t)bounds.low > (uintptr_t)state->stack_low ||
        (uintptr_t)bounds.high < (uintptr_t)state->stack_high) {
        scoop_thread_fatal("published stack range is outside the current OS thread stack");
    }
    state->stack_low = bounds.low;
    state->stack_high = bounds.high;
}
