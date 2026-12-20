#include <stdlib.h>
#include "../../managed_entries.h"
#include "../../thread.h"

void *scoop_rt_prepare_throwable(void *exception, const ScoopTypeDescriptor *trace_bytes_td) {
    return scoop_rt_prepare_throwable_impl(exception, trace_bytes_td, 0, 0, 0);
}
void scoop_rt_throwable_print_stack_trace(void *exception) {
    scoop_rt_throwable_print_stack_trace_impl(exception, 0, 0, 0);
}
void scoop_rt_safepoint(void) { scoop_rt_safepoint_impl(0, 0, 0); }
void *scoop_runtime_alloc_slow(const ScoopTypeDescriptor *td, uint64_t size) {
    if (size > SIZE_MAX)
        abort();
    return scoop_runtime_alloc_slow_impl(td, size, 0, 0, 0);
}
void scoop_rt_gc_collect(void) { scoop_rt_gc_collect_impl(0, 0, 0); }
const ScoopString *scoop_rt_string_concat(const ScoopString *left, const ScoopString *right) {
    return scoop_rt_string_concat_impl(left, right, 0, 0, 0);
}
uint64_t scoop_rt_init_enter(const ScoopInitializationUnitDescriptorV1 *unit) {
    return scoop_rt_init_enter_impl(unit, 0, 0, 0);
}
void scoop_rt_init_succeed(const ScoopInitializationUnitDescriptorV1 *unit) {
    scoop_rt_init_succeed_impl(unit, 0, 0, 0);
}
void scoop_rt_init_fail(const ScoopInitializationUnitDescriptorV1 *unit, void *exception) {
    scoop_rt_init_fail_impl(unit, exception, 0, 0, 0);
}
void *scoop_rt_init_failure(const ScoopInitializationUnitDescriptorV1 *unit) {
    return scoop_rt_init_failure_impl(unit, 0, 0, 0);
}
const ScoopString *scoop_rt_init_cycle_message(const ScoopInitializationUnitDescriptorV1 *unit) {
    return scoop_rt_init_cycle_message_impl(unit, 0, 0, 0);
}
void *scoop_rt_context_push(const uint64_t *cell, void *value, const ScoopTypeDescriptor *node_td) {
    return scoop_rt_context_push_impl(cell, value, node_td, 0, 0, 0);
}
void *scoop_rt_context_ensure_root(const ScoopTypeDescriptor *task_td) {
    return scoop_rt_context_ensure_root_impl(task_td, 0, 0, 0);
}
void scoop_rt_enter_native_safe(ScoopThreadTransition *transition, uintptr_t managed_stack_low) {
    scoop_rt_enter_native_safe_impl(transition, managed_stack_low, 0, 0, 0);
}
void scoop_rt_enter_native_borrowed(ScoopThreadTransition *transition,
                                    uintptr_t managed_stack_low) {
    scoop_rt_enter_native_borrowed_impl(transition, managed_stack_low, 0, 0, 0);
}
