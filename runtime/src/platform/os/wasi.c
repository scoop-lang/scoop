#define _POSIX_C_SOURCE 200809L
#include "../platform.h"
#include "../primitives.h"
#include <errno.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

extern char __stack_low, __stack_high;
static bool bounds(ScoopPlatformStackBounds *range, ScoopPlatformError *error) {
    (void)error;
    *range = (ScoopPlatformStackBounds){&__stack_low, &__stack_high};
    return true;
}

static size_t page(void) { return 65536; }
static size_t processors(size_t limit) { return limit != 0; }

void *scoop_runtime_platform_aligned_allocate(size_t a, size_t n) {
    if (!a || n > SIZE_MAX - (a - 1))
        return NULL;
    return aligned_alloc(a, (n + a - 1) & ~(a - 1));
}
void scoop_runtime_platform_aligned_free(void *p) { free(p); }

static bool reserve(size_t n, size_t align, void **p, ScoopPlatformError *error) {
    *p = scoop_runtime_platform_aligned_allocate(align, n);
    if (!*p && error)
        error->code = SCOOP_PLATFORM_VM_OPERATION_FAILED;
    return *p != NULL;
}
static bool release(void *p, size_t n, ScoopPlatformError *error) {
    (void)n;
    (void)error;
    free(p);
    return true;
}
static bool discard(void *p, size_t n, ScoopPlatformError *error) {
    (void)p;
    (void)n;
    // Linear memory cannot shrink. Keep the pages available to the heap.
    if (error)
        error->code = SCOOP_PLATFORM_VM_OPERATION_FAILED;
    return false;
}
static bool quarantine(void *p, size_t n, ScoopPlatformError *error) {
    (void)error;
    // There is no page protection in WASI. Poison quarantined blocks in stress mode.
    memset(p, 0xa5, n);
    return true;
}
static void resident(uint64_t *current, uint64_t *peak) {
    // WASI does not expose the host's resident set.
    *current = *peak = 0;
}
const ScoopThreadVmOps scoop_wasi_thread_vm_ops = {.stack_bounds = bounds,
                                                   .reserve_read_write = reserve,
                                                   .page_size = page,
                                                   .physical_processor_count = processors,
                                                   .protect_none = quarantine,
                                                   .release_mapping = release,
                                                   .discard_pages = discard,
                                                   .resident_memory = resident};

bool scoop_runtime_platform_monotonic_ns(uint64_t *value) {
    struct timespec t;
    if (clock_gettime(CLOCK_MONOTONIC, &t))
        return false;
    *value = (uint64_t)t.tv_sec * 1000000000 + t.tv_nsec;
    return true;
}
bool scoop_runtime_platform_thread_cpu_ns(uint64_t *value) {
    // Preview 1 hosts need not expose a thread CPU clock. Report elapsed
    // collector time on this single-thread target.
    return scoop_runtime_platform_monotonic_ns(value);
}

// Preview 1 command modules have a single mutator and no worker threads.
int scoop_runtime_platform_mutex_init(ScoopPlatformMutex *m) {
    *m = 0;
    return 0;
}
int scoop_runtime_platform_mutex_lock(ScoopPlatformMutex *m) {
    if (*m)
        return EDEADLK;
    *m = 1;
    return 0;
}
int scoop_runtime_platform_mutex_unlock(ScoopPlatformMutex *m) {
    if (!*m)
        return EPERM;
    *m = 0;
    return 0;
}
void scoop_runtime_platform_mutex_destroy(ScoopPlatformMutex *m) {
    if (*m)
        abort();
}
int scoop_runtime_platform_condition_wait(ScoopPlatformCondition *c, ScoopPlatformMutex *m) {
    (void)c;
    (void)m;
    return EDEADLK;
}
int scoop_runtime_platform_condition_wait_for(ScoopPlatformCondition *c, ScoopPlatformMutex *m,
                                              uint32_t us) {
    (void)c;
    (void)m;
    (void)us;
    return ENOTSUP;
}
int scoop_runtime_platform_condition_signal(ScoopPlatformCondition *c) {
    (void)c;
    return 0;
}
int scoop_runtime_platform_condition_broadcast(ScoopPlatformCondition *c) {
    (void)c;
    return 0;
}
int scoop_runtime_platform_once(ScoopPlatformOnce *once, void (*initialize)(void)) {
    if (*once == 1)
        return EDEADLK;
    if (!*once) {
        *once = 1;
        initialize();
        *once = 2;
    }
    return 0;
}
int scoop_runtime_platform_thread_create(ScoopPlatformThread *thread, void *(*entry)(void *),
                                         void *arg) {
    (void)thread;
    (void)entry;
    (void)arg;
    return ENOTSUP;
}
int scoop_runtime_platform_thread_join(ScoopPlatformThread thread) {
    (void)thread;
    return ENOTSUP;
}
