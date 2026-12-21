#include "eh_internal.h"
#include "throwable.h"
#include "process_termination.h"

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

#include "generated_entries.h"
#include "scoop_rt.h"
#include "thread.h"

static _Noreturn void scoop_eh_state_error(const char *reason) {
    fprintf(stderr, "scoop: fatal exception state error: %s\n", reason);
    abort();
}

static void scoop_eh_register_record(ScoopThreadState *thread, ScoopExceptionRecord *record) {
    record->active_previous = NULL;
    record->active_next = thread->active_exceptions;
    if (record->active_next != NULL) {
        record->active_next->active_previous = record;
    }
    thread->active_exceptions = record;
}

static void scoop_eh_unregister_record(ScoopThreadState *thread, ScoopExceptionRecord *record) {
    if (record->active_previous != NULL) {
        record->active_previous->active_next = record->active_next;
    } else if (thread->active_exceptions == record) {
        thread->active_exceptions = record->active_next;
    } else {
        scoop_eh_state_error("active record links are corrupt");
    }
    if (record->active_next != NULL) {
        record->active_next->active_previous = record->active_previous;
    }
}

static ScoopExceptionRecord *scoop_eh_allocate_record(const void *object, ScoopThreadState *owner) {
    const ScoopObjectHeader *header = object;
    if (header->td->instance_shape.instance_kind != SCOOP_TYPE_INSTANCE_FIXED_OBJECT_V1) {
        scoop_eh_state_error("throw source must be a fixed object");
    }
    ScoopExceptionRecord *record = calloc(1, sizeof *record);
    if (record == NULL) {
        scoop_eh_state_error("out of memory allocating an exception record");
    }
    record->state = SCOOP_EXCEPTION_IN_FLIGHT;
    record->object = (void *)object;
    record->owner = owner;
    return record;
}

static void scoop_eh_pop_caught(ScoopThreadState *thread, ScoopExceptionRecord *record) {
    if (thread->caught_exception_top != record) {
        scoop_eh_state_error("catch frames ended out of LIFO order");
    }
    thread->caught_exception_top = record->caught_previous;
    record->caught_previous = NULL;
}

/* Keep record ownership and the catch stack common to both transports. */
#ifdef SCOOP_EXPLICIT_EH
#include "eh/explicit.h"
#else
#include "eh/unwind.h"
#endif

void scoop_rt_throw(const void *object) {
    ScoopThreadState *thread = scoop_thread_require_managed();
    if (object == NULL) {
        scoop_eh_state_error("throw source is null");
    }

    ScoopExceptionRecord *record = scoop_eh_allocate_record(object, thread);
    scoop_eh_register_record(thread, record);
    scoop_eh_raise(record);
}

void *scoop_rt_begin_catch(void *raw_exception) {
    ScoopThreadState *thread = scoop_thread_require_managed();
    ScoopExceptionRecord *record = scoop_eh_catch_record(raw_exception);
    if (record->owner != thread || record->state != SCOOP_EXCEPTION_IN_FLIGHT ||
        record->caught_previous != NULL) {
        scoop_eh_state_error("begin-catch observed an invalid record state");
    }
    record->caught_previous = thread->caught_exception_top;
    record->state = SCOOP_EXCEPTION_CAUGHT;
    thread->caught_exception_top = record;
    return record->object;
}

void scoop_rt_end_catch(void) {
    ScoopThreadState *thread = scoop_thread_require_managed();
    ScoopExceptionRecord *record = thread->caught_exception_top;
    if (record == NULL || record->owner != thread) {
        scoop_eh_state_error("end-catch has no active catch frame");
    }

    if (record->state == SCOOP_EXCEPTION_RETHROWING) {
        scoop_eh_pop_caught(thread, record);
        record->state = SCOOP_EXCEPTION_IN_FLIGHT;
        return;
    }
    if (record->state != SCOOP_EXCEPTION_CAUGHT) {
        scoop_eh_state_error("end-catch observed an invalid record state");
    }
    scoop_eh_pop_caught(thread, record);
    scoop_eh_delete_record(thread, record);
}

void scoop_rt_rethrow(void) {
    ScoopThreadState *thread = scoop_thread_require_managed();
    ScoopExceptionRecord *record = thread->caught_exception_top;
    if (record == NULL || record->owner != thread || record->state != SCOOP_EXCEPTION_CAUGHT) {
        scoop_eh_state_error("rethrow has no current caught exception");
    }
    record->state = SCOOP_EXCEPTION_RETHROWING;
    scoop_eh_resume(thread, record);
}

void scoop_eh_prepare_shutdown(void) {
    ScoopThreadState *thread = scoop_thread_current_required();
    if (thread->caught_exception_top != NULL || thread->active_exceptions != NULL) {
        scoop_eh_state_error("runtime shutdown with active exception records");
    }
}
