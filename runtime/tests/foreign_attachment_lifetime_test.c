#include <pthread.h>

#include "../../sysroot/src/scoop.window/native/hmos/scoop_window_hmos.h"
#include "nursery_fixture.h"

typedef struct Shared {
    pthread_mutex_t mutex;
    pthread_cond_t changed;
    bool ready;
    bool finish;
} Shared;

static void *owned_worker(void *argument) {
    Shared *shared = argument;
    assert(!scoop_rt_thread_debug_is_attached());
    scoop_window_hmos_ensure_thread_attachment();
    ScoopThreadState *state = scoop_thread_current_required();
    assert(scoop_rt_thread_debug_count() == 2);

    for (uint64_t index = 0; index < 4; ++index) {
        scoop_window_hmos_ensure_thread_attachment();
        assert(scoop_thread_current_required() == state);
        ScoopCallbackThreadEntry entry = {0};
        scoop_thread_enter_callback(&entry, __builtin_frame_address(0));
        NurseryNode *node = nursery_node(index + 17);
        void **slot = (void **)&node;
        ScoopNativeRootFrame roots;
        scoop_rt_push_native_roots(&roots, &slot, 1);
        nursery_collect(index % 2 == 0);
        assert(node->value == index + 17);
        scoop_rt_pop_native_roots(&roots);
        scoop_thread_leave_callback(&entry);
        assert(scoop_thread_current_required() == state);
        assert(atomic_load(&state->poll.mode) == SCOOP_THREAD_NATIVE_SAFE);
        assert(scoop_rt_thread_debug_count() == 2);
    }

    assert(pthread_mutex_lock(&shared->mutex) == 0);
    shared->ready = true;
    assert(pthread_cond_signal(&shared->changed) == 0);
    while (!shared->finish)
        assert(pthread_cond_wait(&shared->changed, &shared->mutex) == 0);
    assert(pthread_mutex_unlock(&shared->mutex) == 0);
    return NULL;
}

static void *borrowed_worker(void *argument) {
    (void)argument;
    assert(scoop_rt_attach_foreign_thread());
    ScoopThreadState *state = scoop_thread_current_required();
    scoop_window_hmos_ensure_thread_attachment();
    assert(scoop_thread_current_required() == state);
    assert(scoop_rt_thread_debug_count() == 2);
    scoop_rt_detach_foreign_thread();
    assert(!scoop_rt_thread_debug_is_attached());
    return NULL;
}

static void *explicit_exit_worker(void *argument) {
    (void)argument;
    scoop_window_hmos_ensure_thread_attachment();
    assert(scoop_rt_thread_debug_count() == 2);
    pthread_exit(NULL);
}

int main(void) {
    const ScoopTypeDescriptor *types[] = {&nursery_node_td};
    scoop_thread_runtime_init();
    scoop_test_image_init(types, 1, NULL, 0, NULL, 0);
    scoop_thread_attach_main();
    scoop_window_hmos_ensure_thread_attachment();
    assert(scoop_rt_thread_debug_count() == 1);

    Shared shared = {.mutex = PTHREAD_MUTEX_INITIALIZER,
                     .changed = PTHREAD_COND_INITIALIZER};
    pthread_t thread;
    assert(pthread_create(&thread, NULL, owned_worker, &shared) == 0);
    assert(pthread_mutex_lock(&shared.mutex) == 0);
    while (!shared.ready)
        assert(pthread_cond_wait(&shared.changed, &shared.mutex) == 0);
    assert(pthread_mutex_unlock(&shared.mutex) == 0);

    scoop_thread_enter_managed((void *)scoop_rt_thread_debug_stack_high());
    uint64_t full_collections = nursery_metrics().full_collections;
    nursery_collect(false);
    assert(nursery_metrics().full_collections == full_collections + 1);
    assert(scoop_rt_thread_debug_last_gc_native_safe_count() >= 1);
    assert(scoop_rt_gc_stats() == 0);
    scoop_thread_leave_managed();

    assert(pthread_mutex_lock(&shared.mutex) == 0);
    shared.finish = true;
    assert(pthread_cond_signal(&shared.changed) == 0);
    assert(pthread_mutex_unlock(&shared.mutex) == 0);
    assert(pthread_join(thread, NULL) == 0);
    assert(scoop_rt_thread_debug_count() == 1);
    assert(pthread_cond_destroy(&shared.changed) == 0);
    assert(pthread_mutex_destroy(&shared.mutex) == 0);

    assert(pthread_create(&thread, NULL, borrowed_worker, NULL) == 0);
    assert(pthread_join(thread, NULL) == 0);
    assert(scoop_rt_thread_debug_count() == 1);
    assert(pthread_create(&thread, NULL, explicit_exit_worker, NULL) == 0);
    assert(pthread_join(thread, NULL) == 0);
    assert(scoop_rt_thread_debug_count() == 1);
    assert(scoop_thread_prepare_shutdown() == 0);
    scoop_thread_detach_main();
    scoop_thread_runtime_finish_shutdown();
    puts("persistent foreign attachments survive callbacks and GC and detach "
         "on thread exit");
    return 0;
}
