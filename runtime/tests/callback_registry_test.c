#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <stdatomic.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <unistd.h>

#include "../src/callback.h"
#include "../src/task_context.h"
#include "../src/thread/testing.h"
#include "nursery_fixture.h"

static const char signature;
static const uint64_t node_scan[] = {4, 16, 24, 32, 40};
static const ScoopTypeDescriptor node_td = {
    .type_id = 802,
    .instance_shape = {.instance_kind = SCOOP_TYPE_INSTANCE_FIXED_OBJECT_V1,
                       .minimum_size = sizeof(ScoopContextNode),
                       .instance_alignment = _Alignof(ScoopContextNode)},
    .object_scan = node_scan,
};

typedef struct Call {
    void *cookie;
    uint64_t error;
    uintptr_t old_closure, old_snapshot;
    pthread_t thread;
    _Atomic(bool) ready, start, blocked, leaving, finish;
} Call;

static _Thread_local Call *worker;
static _Thread_local Call *during_collection;

static void await(_Atomic(bool) *flag) {
    while (!atomic_load(flag))
        sched_yield();
}

void scoop_thread_test_point(ScoopThreadTestPoint point) {
    if (point == SCOOP_TEST_COLLECTOR_STOPPED && during_collection != NULL) {
        /* Acquire the lease before relocation, but read both roots afterwards. */
        atomic_store(&during_collection->start, true);
        await(&during_collection->blocked);
    }
    if (worker != NULL && point == SCOOP_TEST_NATIVE_RETURNING_BLOCKED) {
        atomic_store(&worker->blocked, true);
    }
    if (worker != NULL && point == SCOOP_TEST_NATIVE_SAFE_PUBLISHED) {
        /* Hold the lease across owner release, table growth or shutdown. */
        atomic_store(&worker->leaving, true);
        await(&worker->finish);
    }
}

static uint64_t adapter(const void *closure, const void *snapshot, void *result,
                        const void *const *args, void **exception) {
    (void)result;
    (void)args;
    assert(scoop_rt_gc_debug_native_root_count() == 0);
    assert(((const NurseryNode *)closure)->value == 42);
    if (worker != NULL && worker->old_closure != 0) {
        assert((uintptr_t)closure != worker->old_closure);
        assert((uintptr_t)snapshot != worker->old_snapshot);
        const ScoopContextNode *node = snapshot;
        assert(((const NurseryNode *)node->slots[0])->value == 73);
    }
    if (worker != NULL && worker->error != 0) {
        *exception = nursery_node(worker->error);
        return SCOOP_FOREIGN_CALLBACK_THREW;
    }
    return SCOOP_FOREIGN_CALLBACK_RETURNED;
}

static void *invoke(void *argument) {
    worker = argument;
    assert(scoop_rt_attach_foreign_thread());
    atomic_store(&worker->ready, true);
    await(&worker->start);
    uint32_t status = scoop_runtime_callback_invoke(worker->cookie, &signature, NULL, NULL);
    assert(status ==
           (worker->error ? SCOOP_FOREIGN_CALLBACK_THREW : SCOOP_FOREIGN_CALLBACK_RETURNED));
    scoop_rt_detach_foreign_thread();
    return NULL;
}

static void spawn(Call *call) {
    assert(pthread_create(&call->thread, NULL, invoke, call) == 0);
    await(&call->ready);
}

static void hold(Call *call) {
    spawn(call);
    atomic_store(&call->start, true);
    await(&call->leaving);
}

static void finish(Call *call) {
    atomic_store(&call->finish, true);
    assert(pthread_join(call->thread, NULL) == 0);
}

static void *registration(uint32_t mode) {
    return scoop_runtime_callback_register(nursery_node(42), adapter, &signature, mode);
}

static void moving_capture(void) {
    NurseryNode *closure = nursery_node(42);
    ScoopContextNode *node = nursery_allocate(&node_td, sizeof *node);
    node->slots[0] = nursery_node(73);
    /* Only the non-collecting registration reads this synthetic task. */
    ScoopTaskContext task = {.root = node};
    *scoop_rt_context_slot = &task;
    void *cookie = scoop_runtime_callback_register(closure, adapter, &signature,
                                                   SCOOP_FOREIGN_CALLBACK_REUSABLE);
    *scoop_rt_context_slot = NULL;
    Call call = {
        .cookie = cookie, .old_closure = (uintptr_t)closure, .old_snapshot = (uintptr_t)node};
    spawn(&call);
    during_collection = &call;
    nursery_collect(true);
    during_collection = NULL;
    await(&call.leaving);
    assert(nursery_metrics().minor_collections == 1);
    assert(scoop_runtime_callback_state(cookie) == SCOOP_FOREIGN_CALLBACK_ACTIVE);
    scoop_runtime_callback_release(cookie);
    assert(scoop_runtime_callback_debug_owner_count(cookie) == 0);
    assert(scoop_runtime_callback_debug_active_count(cookie) == 1);

    void *other[257];
    for (unsigned i = 0; i < 257; ++i)
        other[i] = registration(SCOOP_FOREIGN_CALLBACK_REUSABLE);
    nursery_collect(false);
    assert(scoop_runtime_callback_debug_live_count() == 258);
    finish(&call);
    assert(scoop_runtime_callback_debug_live_count() == 257);
    for (unsigned i = 0; i < 257; ++i)
        scoop_runtime_callback_release(other[i]);
}

static uint64_t moving_throw(const void *closure, const void *snapshot, void *result,
                             const void *const *args, void **exception) {
    (void)snapshot;
    (void)result;
    (void)args;
    /* Only the outer borrowed frame is on the native chain. Model the
     * adapter's live argument in the fixture's managed stack map instead. */
    assert(scoop_rt_gc_debug_native_root_count() == 1);
    uintptr_t before = (uintptr_t)closure;
    _Alignas(16) uintptr_t frame[4] = {
        before, 0, (uintptr_t)scoop_thread_current_required()->managed_stack_boundary, 0};
    ScoopManagedAnchor anchor;
    scoop_thread_push_managed_anchor(&anchor, 0x1010, (uintptr_t)frame, (uintptr_t)&frame[2]);
    scoop_gc_collect_minor_internal();
    scoop_thread_pop_managed_anchor(&anchor);
    assert(frame[0] != before && ((NurseryNode *)frame[0])->value == 42);
    *exception = (void *)frame[0];
    return SCOOP_FOREIGN_CALLBACK_THREW;
}

static void borrowed_reentry(void) {
    void *cookie = scoop_runtime_callback_register(nursery_node(42), moving_throw, &signature,
                                                   SCOOP_FOREIGN_CALLBACK_REUSABLE);
    void *outer = nursery_node(63);
    uintptr_t before = (uintptr_t)outer;
    _Alignas(16) uintptr_t frame[4] = {0};
    frame[2] = (uintptr_t)scoop_thread_current_required()->managed_stack_boundary;
    ScoopCallerRootFrame caller;
    scoop_rt_push_caller_roots(&caller, NULL, 0);
    ScoopThreadTransition transition = {0};
    scoop_rt_enter_native_borrowed_impl(&transition, (uintptr_t)frame, 0x1010, (uintptr_t)frame,
                                        (uintptr_t)&frame[2]);
    ScoopNativeRootFrame roots;
    void **slots[] = {&outer};
    scoop_rt_push_native_roots(&roots, slots, 1);
    assert(scoop_runtime_callback_invoke(cookie, &signature, NULL, NULL) ==
           SCOOP_FOREIGN_CALLBACK_THREW);
    assert((uintptr_t)outer != before && ((NurseryNode *)outer)->value == 63);
    scoop_rt_pop_native_roots(&roots);
    scoop_rt_leave_native_borrowed(&transition);
    scoop_rt_pop_caller_roots(&caller);
    nursery_collect(false);
    const NurseryNode *failure = scoop_runtime_callback_failure(cookie);
    assert(failure != NULL && failure->value == 42);
    scoop_runtime_callback_release(cookie);
}

static void concurrent_failures(void) {
    void *cookie = registration(SCOOP_FOREIGN_CALLBACK_REUSABLE);
    Call first = {.cookie = cookie, .error = 11};
    Call second = {.cookie = cookie, .error = 22};
    hold(&first);
    hold(&second);
    assert(scoop_runtime_callback_debug_active_count(cookie) == 2);
    finish(&second);
    assert(scoop_runtime_callback_state(cookie) == SCOOP_FOREIGN_CALLBACK_FAILED);
    nursery_collect(true);
    finish(&first);
    nursery_collect(false);
    const NurseryNode *error = scoop_runtime_callback_failure(cookie);
    assert(error != NULL && error->value == 22);
    assert(scoop_runtime_callback_debug_active_count(cookie) == 0);
    scoop_runtime_callback_release(cookie);
}

static void *repeat_invocation(void *cookie) {
    assert(scoop_rt_attach_foreign_thread());
    for (unsigned i = 0; i < 4096; ++i) {
        assert(scoop_runtime_callback_invoke(cookie, &signature, NULL, NULL) ==
               SCOOP_FOREIGN_CALLBACK_RETURNED);
    }
    scoop_rt_detach_foreign_thread();
    return NULL;
}

static void concurrent_queries(void) {
    /* A held lease gives an exact lower bound while queries close and reopen
     * the counters around concurrent fast claims and returns. */
    enum { CALLERS = 4 };
    void *cookie = registration(SCOOP_FOREIGN_CALLBACK_REUSABLE);
    Call held = {.cookie = cookie};
    hold(&held);
    pthread_t callers[CALLERS];
    for (unsigned i = 0; i < CALLERS; ++i)
        assert(pthread_create(&callers[i], NULL, repeat_invocation, cookie) == 0);
    for (unsigned i = 0; i < 4096; ++i) {
        uint64_t active = scoop_runtime_callback_debug_active_count(cookie);
        assert(active >= 1 && active <= CALLERS + 1);
        assert(scoop_runtime_callback_state(cookie) == SCOOP_FOREIGN_CALLBACK_ACTIVE);
    }
    for (unsigned i = 0; i < CALLERS; ++i)
        assert(pthread_join(callers[i], NULL) == 0);
    assert(scoop_runtime_callback_debug_active_count(cookie) == 1);
    finish(&held);
    assert(scoop_runtime_callback_debug_active_count(cookie) == 0);
    assert(scoop_runtime_callback_state(cookie) == SCOOP_FOREIGN_CALLBACK_REGISTERED);
    scoop_runtime_callback_release(cookie);
}

static void release_last_owner(void) {
    /* More attachments than lanes. Hold one lease per worker and let them
     * leave simultaneously after closing the registration to fast calls. */
    Call calls[19] = {0};
    void *cookie = registration(SCOOP_FOREIGN_CALLBACK_REUSABLE);
    for (unsigned i = 0; i < 19; i++) {
        calls[i].cookie = cookie;
        hold(&calls[i]);
        assert(scoop_runtime_callback_debug_active_count(cookie) == i + 1);
    }
    scoop_runtime_callback_release(cookie);
    assert(scoop_runtime_callback_debug_active_count(cookie) == 19);
    for (unsigned i = 0; i < 19; i++)
        atomic_store(&calls[i].finish, true);
    for (unsigned i = 0; i < 19; i++)
        assert(pthread_join(calls[i].thread, NULL) == 0);
    assert(scoop_runtime_callback_debug_live_count() == 0);
}

static void shutdown_with_active_calls(void) {
    void *cookie = registration(SCOOP_FOREIGN_CALLBACK_REUSABLE);
    scoop_runtime_callback_retain(cookie);
    Call a = {.cookie = cookie}, b = {.cookie = cookie};
    Call once = {.cookie = registration(SCOOP_FOREIGN_CALLBACK_ONE_SHOT)};
    hold(&a);
    hold(&b);
    hold(&once);
    assert(scoop_runtime_callback_debug_owner_count(once.cookie) == 0);
    ScoopCallbackShutdownCounts counts = scoop_callback_prepare_shutdown();
    assert(counts.active == 3 && counts.owned_tokens == 1);
    finish(&once);
    finish(&b);
    finish(&a);
    assert(scoop_runtime_callback_state(cookie) == SCOOP_FOREIGN_CALLBACK_REGISTERED);
    scoop_runtime_callback_release(cookie);
    scoop_runtime_callback_release(cookie);
}

enum Invalid { STALE, MISMATCH, REPEATED, CLOSED, UNBALANCED };

static void rejected_invocation(enum Invalid error) {
    pid_t child = fork();
    assert(child >= 0);
    if (child == 0) {
        struct rlimit limit = {0, 0};
        assert(setrlimit(RLIMIT_CORE, &limit) == 0);
        if (error == UNBALANCED) {
            scoop_thread_leave_managed();
            ScoopCallbackThreadEntry entry = {0};
            scoop_thread_enter_callback(&entry, NULL, __builtin_frame_address(0));
            ScoopNativeRootFrame frame;
            scoop_rt_push_native_roots(&frame, NULL, 0);
            scoop_thread_leave_callback(&entry);
            _exit(0);
        }
        void *cookie = registration(error == REPEATED ? SCOOP_FOREIGN_CALLBACK_ONE_SHOT
                                                      : SCOOP_FOREIGN_CALLBACK_REUSABLE);
        if (error == STALE) {
            scoop_runtime_callback_release(cookie);
            void *replacement = registration(SCOOP_FOREIGN_CALLBACK_REUSABLE);
            assert(replacement != cookie);
        } else if (error == REPEATED) {
            scoop_runtime_callback_retain(cookie);
        } else if (error == CLOSED) {
            scoop_callback_prepare_shutdown();
        }
        scoop_thread_leave_managed();
        if (error == REPEATED) {
            scoop_runtime_callback_invoke(cookie, &signature, NULL, NULL);
            assert(scoop_runtime_callback_state(cookie) == SCOOP_FOREIGN_CALLBACK_COMPLETED);
        }
        scoop_runtime_callback_invoke(cookie, error == MISMATCH ? NULL : &signature, NULL, NULL);
        _exit(0);
    }
    int status;
    assert(waitpid(child, &status, 0) == child);
    assert(WIFSIGNALED(status) && WTERMSIG(status) == SIGABRT);
}

int main(void) {
    alarm(45);
    const ScoopTypeDescriptor *types[] = {&nursery_node_td, &node_td};
    scoop_thread_runtime_init();
    scoop_test_image_init(types, 2, NULL, 0, NULL, 0);
    scoop_thread_attach_main();
    scoop_callback_runtime_init();
    scoop_thread_enter_managed((void *)scoop_rt_thread_debug_stack_high());
    rejected_invocation(STALE);
    rejected_invocation(MISMATCH);
    rejected_invocation(REPEATED);
    rejected_invocation(CLOSED);
    rejected_invocation(UNBALANCED);
    moving_capture();
    borrowed_reentry();
    concurrent_failures();
    concurrent_queries();
    assert(scoop_runtime_callback_debug_live_count() == 0);
    release_last_owner();
    shutdown_with_active_calls();
    assert(scoop_runtime_callback_debug_live_count() == 0);
    scoop_thread_leave_managed();
    scoop_thread_prepare_shutdown();
    scoop_thread_detach_main();
    scoop_thread_runtime_finish_shutdown();
    return 0;
}
