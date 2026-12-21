#define _POSIX_C_SOURCE 200809L
#include "internal.h"

/* Targets without pthread exit keys use explicit detach or the callback scope. */
ScoopThreadState *scoop_thread_attach_foreign(void) {
    return scoop_thread_current() == NULL ? scoop_thread_register_foreign() : NULL;
}

bool scoop_rt_attach_foreign_thread(void) { return scoop_thread_attach_foreign() != NULL; }

void scoop_rt_detach_foreign_thread(void) {
    scoop_thread_detach_foreign(scoop_thread_current_required());
}
