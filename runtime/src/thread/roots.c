#include "internal.h"

void scoop_rt_push_caller_roots(ScoopCallerRootFrame *frame, ScoopCallerRootEntry *entries,
                                uint64_t count) {
    ScoopThreadState *state = scoop_thread_require_managed();
    if (frame == NULL) {
        scoop_thread_fatal("invalid caller root frame");
    }
#ifndef SCOOP_EXPLICIT_FRAMES
    if (count != 0 && entries == NULL) {
        scoop_thread_fatal("invalid caller root frame");
    }
#endif
    for (uint64_t i = 0; entries != NULL && i < count; i++) {
        if (entries[i].base == NULL || entries[i].scan == NULL) {
            scoop_thread_fatal("invalid caller root frame");
        }
    }
#ifndef SCOOP_EXPLICIT_FRAMES
    for (ScoopCallerRootFrame *active = state->caller_roots; active != NULL;
         active = active->previous) {
        if (active == frame) {
            scoop_thread_fatal("caller root frame is already active");
        }
    }
#else
    if (state->caller_roots == frame) scoop_thread_fatal("duplicate caller root frame");
#endif
    frame->previous = state->caller_roots;
    frame->entries = entries;
    frame->count = count;
    state->caller_roots = frame;
}
void scoop_rt_pop_caller_roots(ScoopCallerRootFrame *frame) {
    ScoopThreadState *state = scoop_thread_require_managed();
    if (frame == NULL || state->caller_roots != frame) {
        scoop_thread_fatal("caller root frames must be popped in LIFO order");
    }
    ScoopCallerRootFrame *previous = frame->previous;
    state->caller_roots = previous;
    frame->previous = NULL;
    frame->entries = NULL;
    frame->count = 0;
}

void scoop_rt_push_pin_frame(ScoopPinFrame *frame, void *object) {
    ScoopThreadState *state = scoop_thread_require_managed();
    if (frame == NULL || object == NULL) {
        scoop_thread_fatal("invalid pin frame");
    }
    frame->previous = state->pin_frames;
    frame->object = object;
    state->pin_frames = frame;
}

void scoop_rt_pop_pin_frame(ScoopPinFrame *frame) {
    ScoopThreadState *state = scoop_thread_require_managed();
    if (frame == NULL || state->pin_frames != frame) {
        scoop_thread_fatal("pin frames must be popped in LIFO order");
    }
    state->pin_frames = frame->previous;
    frame->previous = NULL;
    frame->object = NULL;
}
