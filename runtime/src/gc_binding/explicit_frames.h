#ifndef SCOOP_GC_EXPLICIT_FRAMES_H
#define SCOOP_GC_EXPLICIT_FRAMES_H

/* Frozen segments are already part of the published caller chain. */
static inline void visit_thread_frames(const ScoopThreadState *thread, bool managed,
                                       ScoopGcRootVisitor visitor) {
    if (managed && thread->managed_anchor == NULL) {
        scoop_gc_roots_fatal("missing managed anchor");
    }
    for (ScoopCallerRootFrame *frame = thread->caller_roots; frame != NULL;
         frame = frame->previous) {
        if (frame->entries == NULL) {
            void **slots = (void **)(frame + 1);
            for (uint64_t index = 0; index < frame->count; index++)
                visitor.visit_slot(&slots[index], visitor.context);
            continue;
        }
        visit_region_entries(frame, visitor);
    }
    visit_native_frames(thread, visitor);
}

#endif
