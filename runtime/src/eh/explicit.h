#ifndef SCOOP_EH_EXPLICIT_H
#define SCOOP_EH_EXPLICIT_H

SCOOP_THREAD_LOCAL ScoopExceptionRecord *scoop_eh_pending;

static inline ScoopExceptionRecord *scoop_eh_catch_record(void *raw) { return raw; }

static inline void scoop_eh_delete_record(ScoopThreadState *thread, ScoopExceptionRecord *record) {
    scoop_eh_unregister_record(thread, record);
    free(record);
}

static inline void scoop_eh_raise(ScoopExceptionRecord *record) { scoop_eh_pending = record; }

static inline void scoop_eh_resume(ScoopThreadState *thread, ScoopExceptionRecord *record) {
    (void)thread;
    scoop_eh_pending = record;
}

#endif
