#ifndef SCOOP_EH_UNWIND_H
#define SCOOP_EH_UNWIND_H

static ScoopExceptionRecord *scoop_eh_record_from_unwind(struct _Unwind_Exception *unwind) {
    if (unwind == NULL) {
        scoop_eh_state_error("invalid Scoop unwind record");
    }
    const uintptr_t unwind_address = (uintptr_t)unwind;
    const size_t unwind_offset = offsetof(ScoopExceptionRecord, unwind);
    if (unwind_address < unwind_offset) {
        scoop_eh_state_error("unwind record address underflow");
    }
    if ((uint64_t)unwind->exception_class != SCOOP_EXCEPTION_CLASS) {
        scoop_eh_state_error("foreign exception entered Scoop catch");
    }
    return (ScoopExceptionRecord *)(unwind_address - unwind_offset);
}

static void scoop_eh_exception_cleanup(_Unwind_Reason_Code reason,
                                       struct _Unwind_Exception *unwind) {
    (void)reason;
    ScoopExceptionRecord *record = scoop_eh_record_from_unwind(unwind);
    ScoopThreadState *thread = scoop_thread_current();
    if (thread == NULL || record->owner != thread || record->state != SCOOP_EXCEPTION_DELETING ||
        record->caught_previous != NULL || thread->caught_exception_top == record) {
        scoop_eh_state_error("cleanup observed a live or foreign catch frame");
    }

    scoop_eh_unregister_record(thread, record);
    free(record);
}

static const char *scoop_eh_reason_name(_Unwind_Reason_Code reason) {
    switch (reason) {
    case _URC_NO_REASON:
        return "no reason";
    case _URC_FOREIGN_EXCEPTION_CAUGHT:
        return "foreign exception caught";
    case _URC_FATAL_PHASE2_ERROR:
        return "fatal phase 2 error";
    case _URC_FATAL_PHASE1_ERROR:
        return "fatal phase 1 error";
    case _URC_NORMAL_STOP:
        return "normal stop";
    case _URC_END_OF_STACK:
        return "end of stack";
    case _URC_HANDLER_FOUND:
        return "handler found";
    case _URC_INSTALL_CONTEXT:
        return "install context";
    case _URC_CONTINUE_UNWIND:
        return "continue unwind";
    }
    return "unknown reason";
}

static _Noreturn void scoop_eh_finish_failed_raise(ScoopExceptionRecord *record,
                                                   _Unwind_Reason_Code reason, const char *phase) {
    if (record->state != SCOOP_EXCEPTION_IN_FLIGHT || record->caught_previous != NULL) {
        scoop_eh_state_error("failed raise left a corrupt exception record");
    }
    ScoopThrowableReport report = {0};
    size_t required;
    while ((required = scoop_throwable_report_copy(record->object, &report)) != 0) {
        scoop_throwable_report_reserve(&report, required);
    }
    record->state = SCOOP_EXCEPTION_DELETING;
    _Unwind_DeleteException(&record->unwind);
    scoop_process_prepare_termination();
    if (reason == _URC_END_OF_STACK) {
        fputs("scoop: uncaught exception: ", stderr);
    } else {
        fprintf(stderr, "scoop: fatal unwind error: %s: %s\n", phase, scoop_eh_reason_name(reason));
    }
    scoop_throwable_report_render(&report, stderr);
    free(report.bytes);
    abort();
}

static inline ScoopExceptionRecord *scoop_eh_catch_record(void *raw) {
    return scoop_eh_record_from_unwind(raw);
}

static inline void scoop_eh_delete_record(ScoopThreadState *thread, ScoopExceptionRecord *record) {
    (void)thread;
    record->state = SCOOP_EXCEPTION_DELETING;
    _Unwind_DeleteException(&record->unwind);
}

static _Noreturn void scoop_eh_raise(ScoopExceptionRecord *record) {
    record->unwind.exception_class = (_Unwind_Exception_Class)SCOOP_EXCEPTION_CLASS;
    record->unwind.exception_cleanup = scoop_eh_exception_cleanup;
    _Unwind_Reason_Code reason = _Unwind_RaiseException(&record->unwind);
    scoop_eh_finish_failed_raise(record, reason, "raise");
}

static _Noreturn void scoop_eh_resume(ScoopThreadState *thread, ScoopExceptionRecord *record) {
    _Unwind_Reason_Code reason = _Unwind_RaiseException(&record->unwind);

    if (thread->caught_exception_top == record) {
        if (record->state != SCOOP_EXCEPTION_RETHROWING) {
            scoop_eh_state_error("failed rethrow changed its catch state");
        }
        scoop_eh_pop_caught(thread, record);
        record->state = SCOOP_EXCEPTION_IN_FLIGHT;
    } else if (record->state != SCOOP_EXCEPTION_IN_FLIGHT || record->caught_previous != NULL) {
        scoop_eh_state_error("failed rethrow left a corrupt catch stack");
    }
    scoop_eh_finish_failed_raise(record, reason, "rethrow");
}

#endif
