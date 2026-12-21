#ifndef SCOOP_GC_MACHINE_FRAMES_H
#define SCOOP_GC_MACHINE_FRAMES_H

static inline void visit_thread_frames(const ScoopThreadState *thread, bool managed,
                                       ScoopGcRootVisitor visitor) {
    if (managed) {
        scoop_gc_visit_managed_stack(thread, visitor);
    }
    for (ScoopCallerRootFrame *frame = thread->caller_roots; frame != NULL;
         frame = frame->previous) {
        visit_region_entries(frame, visitor);
    }
    visit_native_frames(thread, visitor);
    for (const ScoopThreadTransition *transition = thread->current_transition; transition != NULL;
         transition = transition->previous) {
        if (transition->caller_roots == NULL || transition->managed_return_pc == 0 ||
            transition->managed_stack_pointer == 0 || transition->managed_frame_pointer == 0 ||
            transition->managed_stack_high == 0) {
            scoop_gc_roots_fatal("native transition has no exact frozen-segment publication");
        }
        scoop_gc_visit_managed_segment(
            thread, transition->managed_return_pc, transition->managed_stack_pointer,
            transition->managed_frame_pointer, transition->managed_stack_high, visitor);
    }
}

#endif
