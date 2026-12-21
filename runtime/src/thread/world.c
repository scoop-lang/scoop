#define _POSIX_C_SOURCE 200809L
#include "internal.h"
#include <errno.h>

static ScoopPlatformMutex scoop_thread_world_lock = SCOOP_PLATFORM_MUTEX_INIT;
static ScoopPlatformCondition scoop_thread_world_changed = SCOOP_PLATFORM_CONDITION_INIT;
static ScoopPlatformCondition quiescence_changed = SCOOP_PLATFORM_CONDITION_INIT;
_Atomic(uint32_t) scoop_thread_world_phase = SCOOP_WORLD_RUNNING;
_Atomic(uint64_t) scoop_thread_gc_epoch;
_Atomic(uint64_t) scoop_thread_last_gc_parked_count;
_Atomic(uint64_t) scoop_thread_last_gc_native_safe_count;

void scoop_thread_registry_lock(void) {
    if (scoop_runtime_platform_mutex_lock(&scoop_thread_world_lock) != 0) {
        scoop_thread_fatal("failed to lock the world");
    }
}
void scoop_thread_registry_unlock(void) {
    if (scoop_runtime_platform_mutex_unlock(&scoop_thread_world_lock) != 0) {
        scoop_thread_fatal("failed to unlock the world");
    }
}

void scoop_thread_world_wait(void) {
    SCOOP_THREAD_TEST_POINT(SCOOP_TEST_WORLD_WAITING);
    if (scoop_runtime_platform_condition_wait(&scoop_thread_world_changed,
                                              &scoop_thread_world_lock) != 0) {
        scoop_thread_fatal("failed to wait for a world-state change");
    }
    SCOOP_THREAD_TEST_POINT(SCOOP_TEST_WORLD_WOKEN);
}

void scoop_thread_world_wait_for_quiescence(void) {
    /* NativeSafe publication deliberately sends no notification. A bounded
     * condition wait releases the world lock so other targets can park. */
    int result = scoop_runtime_platform_condition_wait_for(&quiescence_changed,
                                                           &scoop_thread_world_lock, 50);
    if (result != 0 && result != ETIMEDOUT) {
        scoop_thread_fatal("failed to wait for quiescent threads");
    }
}

void scoop_thread_notify_quiescence(void) {
    if (scoop_runtime_platform_condition_signal(&quiescence_changed) != 0) {
        scoop_thread_fatal("failed to notify the collector of quiescence");
    }
}

void scoop_thread_world_broadcast(void) {
    if (scoop_runtime_platform_condition_broadcast(&scoop_thread_world_changed) != 0) {
        scoop_thread_fatal("failed to broadcast a world-state change");
    }
}

void scoop_thread_wait_for_running_world(void) {
    while (atomic_load_explicit(&scoop_thread_world_phase, memory_order_acquire) !=
           SCOOP_WORLD_RUNNING) {
        scoop_thread_world_wait();
    }
}
