#include <pthread.h>

#include "../src/gc/mutator_internal.h"
#include "nursery_fixture.h"

enum { worker_count = 16 };
static pthread_mutex_t mutex = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t changed = PTHREAD_COND_INITIALIZER;
static unsigned ready;
static bool finish;
static pthread_key_t host_cleanup;

static void allocate_in_callback(void) {
    ScoopCallbackThreadEntry entry = {0};
    scoop_thread_enter_callback(&entry, NULL, __builtin_frame_address(0));
    nursery_node(17);
    scoop_thread_leave_callback(&entry);
}

static void *idle_worker(void *argument) {
    (void)argument;
    assert(scoop_rt_attach_foreign_thread());
    ScoopThreadState *state = scoop_thread_current_required();

    /* Serialize each pair so no intervening collection invalidates the cursor. */
    assert(pthread_mutex_lock(&mutex) == 0);
    ScoopCallbackThreadEntry first = {0}, second = {0};
    scoop_thread_enter_callback(&first, state, __builtin_frame_address(0));
    nursery_node(1);
    void *cursor = state->mutator->allocation.cursor;
    size_t reserves = state->mutator->reserved_count;
    assert(cursor != NULL && reserves == 3);
    scoop_thread_leave_callback(&first);
    assert(atomic_load(&state->poll.mode) == SCOOP_THREAD_NATIVE_SAFE);
    assert(!scoop_rt_attach_foreign_thread());
    scoop_thread_enter_callback(&second, state, __builtin_frame_address(0));
    assert(state == scoop_thread_current_required());
    assert(state->mutator->allocation.cursor == cursor);
    assert(state->mutator->reserved_count == reserves);
    assert(nursery_node(2) == cursor);
    scoop_thread_leave_callback(&second);
    ++ready;
    assert(pthread_cond_broadcast(&changed) == 0);
    while (!finish)
        assert(pthread_cond_wait(&changed, &mutex) == 0);

    /* The main thread collected while all owners were idle. Refill on reentry. */
    scoop_thread_enter_callback(&first, state, __builtin_frame_address(0));
    assert(scoop_gc_mutator_is_retired(state->mutator));
    nursery_node(3);
    scoop_thread_leave_callback(&first);
    assert(pthread_mutex_unlock(&mutex) == 0);
    return NULL;
}

/* A native library can deliver a last callback from its own pthread destructor. */
static void last_host_callback(void *argument) {
    (void)argument;
    ScoopThreadState *temporary = scoop_thread_attach_foreign();
    assert(scoop_rt_thread_debug_count() == 2);
    allocate_in_callback();
    if (temporary != NULL)
        scoop_thread_detach_foreign(temporary);
    scoop_rt_attach_foreign_thread();
    allocate_in_callback();
}

static void *host_cleanup_worker(void *argument) {
    (void)argument;
    assert(scoop_rt_attach_foreign_thread());
    assert(pthread_setspecific(host_cleanup, &host_cleanup) == 0);
    return NULL;
}

static void *early_detach(void *argument) {
    (void)argument;
    /* An owner hook reached during an automatic callback must only borrow it. */
    ScoopThreadState *temporary = scoop_thread_attach_foreign();
    assert(temporary != NULL && !scoop_rt_attach_foreign_thread());
    allocate_in_callback();
    scoop_thread_detach_foreign(temporary);
    for (unsigned i = 0; i < 2; ++i) {
        assert(scoop_rt_attach_foreign_thread());
        assert(!scoop_rt_attach_foreign_thread());
        allocate_in_callback();
        scoop_rt_detach_foreign_thread();
        assert(!scoop_rt_thread_debug_is_attached() && scoop_rt_allocation_context == NULL);
    }
    return NULL;
}

static void *exit_with_live_tlab(void *argument) {
    (void)argument;
    assert(scoop_rt_attach_foreign_thread());
    ScoopCallbackThreadEntry entry = {0};
    scoop_thread_enter_callback(&entry, NULL, __builtin_frame_address(0));
    NurseryNode *node = nursery_node(41);
    void **slot = (void **)&node;
    ScoopNativeRootFrame roots;
    scoop_rt_push_native_roots(&roots, &slot, 1);
    nursery_collect(true);
    nursery_collect(false);
    assert(node->value == 41);
    scoop_rt_pop_native_roots(&roots);
    nursery_node(42);
    scoop_thread_leave_callback(&entry);
    pthread_exit(NULL);
}

int main(void) {
    assert(setenv("SCOOP_GC_NURSERY_MAX_MIB", "1", 1) == 0);
    const ScoopTypeDescriptor *types[] = {&nursery_node_td};
    scoop_thread_runtime_init();
    scoop_test_image_init(types, 1, NULL, 0, NULL, 0);
    scoop_thread_attach_main();
    assert(pthread_key_create(&host_cleanup, last_host_callback) == 0);
    assert(!scoop_rt_attach_foreign_thread());

    pthread_t threads[worker_count];
    for (unsigned i = 0; i < worker_count; ++i)
        assert(pthread_create(&threads[i], NULL, idle_worker, NULL) == 0);
    assert(pthread_mutex_lock(&mutex) == 0);
    while (ready != worker_count)
        assert(pthread_cond_wait(&changed, &mutex) == 0);
    assert(scoop_rt_thread_debug_count() == worker_count + 1);
    scoop_thread_enter_managed((void *)scoop_rt_thread_debug_stack_high());
    assert(scoop_gc_heap_state.nursery_bytes <= ((size_t)1 << 20));
    nursery_collect(true);
    assert(scoop_gc_heap_state.nursery_bytes == 0);
    nursery_collect(false);
    assert(scoop_rt_thread_debug_last_gc_native_safe_count() >= worker_count);
    assert(scoop_rt_gc_stats() == 0);
    scoop_thread_leave_managed();
    finish = true;
    assert(pthread_cond_broadcast(&changed) == 0);
    assert(pthread_mutex_unlock(&mutex) == 0);
    for (unsigned i = 0; i < worker_count; ++i)
        assert(pthread_join(threads[i], NULL) == 0);
    assert(scoop_rt_thread_debug_count() == 1);

    pthread_t worker;
    assert(pthread_create(&worker, NULL, early_detach, NULL) == 0);
    assert(pthread_join(worker, NULL) == 0);
    assert(scoop_rt_thread_debug_count() == 1);
    assert(pthread_create(&worker, NULL, exit_with_live_tlab, NULL) == 0);
    assert(pthread_join(worker, NULL) == 0);
    assert(pthread_create(&worker, NULL, host_cleanup_worker, NULL) == 0);
    assert(pthread_join(worker, NULL) == 0);
    assert(pthread_key_delete(host_cleanup) == 0);
    assert(scoop_thread_prepare_shutdown() == 0);
    assert(nursery_metrics().allocated_bytes == (3 * worker_count + 7) * sizeof(NurseryNode));
    scoop_thread_detach_main();
    scoop_thread_runtime_finish_shutdown();
    puts("persistent foreign attachments survive callbacks and GC and detach on thread exit");
    return 0;
}
