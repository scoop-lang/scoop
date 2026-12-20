#include "../stack_trace.h"
#include <stdlib.h>

/* Explicit roots carry no machine return PCs. */
bool scoop_stack_trace_enabled;

void scoop_trace_capture_frames(ScoopTraceFrames *frames, uintptr_t caller_pc) {
    (void)caller_pc;
    *frames = (ScoopTraceFrames){0};
}
ScoopTraceBuffer scoop_trace_complete(ScoopTraceFrames *frames) {
    (void)frames;
    return (ScoopTraceBuffer){0};
}
void scoop_trace_write(const void *bytes, ScoopTraceWriter writer) {
    (void)bytes;
    writer.write(writer.context, SCOOP_TRACE_DISABLED_MESSAGE,
                 sizeof(SCOOP_TRACE_DISABLED_MESSAGE) - 1);
}
void scoop_trace_render(const void *bytes, FILE *stream) {
    (void)bytes;
    fputs(SCOOP_TRACE_DISABLED_MESSAGE, stream);
}
void *scoop_trace_allocate(size_t bytes) {
    void *storage = malloc(bytes);
    if (!storage && bytes)
        abort();
    return storage;
}
