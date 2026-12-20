#define _POSIX_C_SOURCE 200809L
#include "internal.h"

#if !defined(_WIN32) && !defined(__wasi__)
static pthread_once_t key_once = PTHREAD_ONCE_INIT;
static pthread_key_t attachment_key;
static _Atomic(bool) key_ready;

static void detach_at_exit(void *state) {
    /* Darwin may have already cleared C TLS. POSIX supplies the owned state. */
    scoop_thread_detach_foreign(state);
}

static void create_attachment_key(void) {
    if (pthread_key_create(&attachment_key, detach_at_exit) != 0)
        scoop_thread_fatal("failed to create the foreign thread attachment key");
    atomic_store_explicit(&key_ready, true, memory_order_release);
}

static ScoopThreadState *exit_attachment(void) {
    if (!atomic_load_explicit(&key_ready, memory_order_acquire))
        return NULL;
    return pthread_getspecific(attachment_key);
}
#endif

ScoopThreadState *scoop_thread_attach_foreign(void) {
    if (scoop_thread_tls != NULL)
        return NULL;
#if !defined(_WIN32) && !defined(__wasi__)
    ScoopThreadState *previous = exit_attachment();
    if (previous != NULL) {
        /* Another pthread destructor reentered after C TLS was cleared. */
        scoop_thread_bind(previous);
        return NULL;
    }
#endif
    return scoop_thread_register_foreign();
}

bool scoop_rt_attach_foreign_thread(void) {
    ScoopThreadState *owned = scoop_thread_attach_foreign();
    if (owned == NULL)
        return false;
#if !defined(_WIN32) && !defined(__wasi__)
    if (pthread_once(&key_once, create_attachment_key) != 0 ||
        pthread_setspecific(attachment_key, owned) != 0) {
        scoop_thread_detach_foreign(owned);
        scoop_thread_fatal("failed to register foreign thread exit cleanup");
    }
#endif
    return true;
}

void scoop_rt_detach_foreign_thread(void) {
#if defined(_WIN32) || defined(__wasi__)
    ScoopThreadState *state = scoop_thread_current_required();
#else
    ScoopThreadState *state = exit_attachment();
    ScoopThreadState *current = scoop_thread_current();
    if (state == NULL || (current != NULL && current != state))
        scoop_thread_fatal("foreign thread detach requires an owned attachment");
    if (pthread_setspecific(attachment_key, NULL) != 0)
        scoop_thread_fatal("failed to clear foreign thread exit cleanup");
#endif
    scoop_thread_detach_foreign(state);
}
