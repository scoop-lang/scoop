#ifndef SCOOP_RT_GENERATED_ENTRIES_H
#define SCOOP_RT_GENERATED_ENTRIES_H

#include <stddef.h>
#include <stdatomic.h>
#include <stdint.h>

#include "scoop_rt.h"

/* Private ABI shared by generated Scoop code and the runtime. Native FFI
 * implementations must include only runtime/include/scoop_rt.h and cannot
 * call any entry declared here directly. */

/* Single-mutator command modules have no TLS base. */
#ifdef SCOOP_SINGLE_MUTATOR
#define SCOOP_THREAD_LOCAL
#else
#define SCOOP_THREAD_LOCAL _Thread_local
#endif

/* Per-thread TLAB ABI used only by generated allocation sequences. */
typedef struct ScoopGcAllocationCounters {
    _Atomic(uint64_t) nursery_objects;
    _Atomic(uint64_t) nursery_bytes;
    _Atomic(uint64_t) direct_objects;
    _Atomic(uint64_t) direct_bytes;
} ScoopGcAllocationCounters;

typedef struct ScoopAllocationContext {
    char *cursor;
    char *limit;
    char *block_start;
    uint64_t *starts;
} ScoopAllocationContext;

_Static_assert(sizeof(ScoopAllocationContext) == 4 * sizeof(void *) && _Alignof(ScoopAllocationContext) == _Alignof(void *),
               "generated allocation context layout drifted");
_Static_assert(offsetof(ScoopAllocationContext, cursor) == 0 &&
                   offsetof(ScoopAllocationContext, limit) == sizeof(void *) &&
                   offsetof(ScoopAllocationContext, block_start) == 2 * sizeof(void *) &&
                   offsetof(ScoopAllocationContext, starts) == 3 * sizeof(void *),
               "generated allocation context offsets drifted");
_Static_assert(sizeof(ScoopGcAllocationCounters) == 32 &&
                   _Alignof(ScoopGcAllocationCounters) == 8 &&
                   offsetof(ScoopGcAllocationCounters, nursery_objects) == 0 &&
                   offsetof(ScoopGcAllocationCounters, nursery_bytes) == 8 &&
                   offsetof(ScoopGcAllocationCounters, direct_objects) == 16 &&
                   offsetof(ScoopGcAllocationCounters, direct_bytes) == 24,
               "generated allocation counters layout drifted");

extern SCOOP_THREAD_LOCAL ScoopAllocationContext *scoop_rt_allocation_context;

/* Only the owning thread writes this state. Generated owner reads may be
 * relaxed; collectors retain acquire/seq_cst reads of other threads. */
typedef struct ScoopPollState {
    _Atomic(uint32_t) mode;
    _Atomic(uint64_t) observed_gc_epoch;
} ScoopPollState;

_Static_assert(sizeof(ScoopPollState) == 16 && _Alignof(ScoopPollState) == 8,
               "generated poll state layout drifted");
_Static_assert(offsetof(ScoopPollState, mode) == 0 &&
                   offsetof(ScoopPollState, observed_gc_epoch) == 8,
               "generated poll state offsets drifted");

extern SCOOP_THREAD_LOCAL ScoopPollState *scoop_rt_poll_state;
/* Native address of the existing thread root, not another managed root. */
struct ScoopTaskContext;
extern SCOOP_THREAD_LOCAL struct ScoopTaskContext **scoop_rt_context_slot;
#ifdef _WIN32
/* PE TLS offsets are relative to the defining DLL's TLS index. */
ScoopAllocationContext *scoop_rt_get_allocation_context(void);
ScoopPollState *scoop_rt_get_poll_state(void);
struct ScoopTaskContext **scoop_rt_get_context_slot(void);
#endif
extern _Atomic(uint32_t) scoop_thread_world_phase;
extern _Atomic(uint64_t) scoop_thread_gc_epoch;

void scoop_runtime_finish_tlab_alloc(void *object, const ScoopTypeDescriptor *td, uint64_t size);

/* ManagedEntry functions. The target-specific entry stub captures the direct
 * managed caller before branching to the corresponding RuntimeInternal
 * implementation declared in managed_entries.h. */
void *scoop_runtime_alloc_slow(const ScoopTypeDescriptor *td, uint64_t size);
void scoop_rt_safepoint(void);
_Noreturn void scoop_rt_fatal(const char *message);
void *scoop_rt_prepare_throwable(void *exception, const ScoopTypeDescriptor *trace_bytes_td);
void scoop_rt_throwable_print_stack_trace(void *exception);
const ScoopString *scoop_rt_string_concat(const ScoopString *left, const ScoopString *right);
/* NoGC leaves: exact type validation and copying cannot safepoint. */
void scoop_rt_unbox_zst(const void *object, const ScoopTypeDescriptor *expected_td);
void scoop_rt_unbox_value(const void *object, const ScoopTypeDescriptor *expected_td,
                          void *destination);
void scoop_rt_gc_collect(void);
#ifndef SCOOP_EXPLICIT_EH
_Noreturn void scoop_rt_throw(const void *object);
_Noreturn void scoop_rt_rethrow(void);
#else
void scoop_rt_throw(const void *object);
void scoop_rt_rethrow(void);
#endif

void *scoop_rt_begin_catch(void *raw_exception);
void scoop_rt_end_catch(void);
uint64_t scoop_rt_init_enter(const ScoopInitializationUnitDescriptorV1 *unit);
void scoop_rt_init_succeed(const ScoopInitializationUnitDescriptorV1 *unit);
void scoop_rt_init_fail(const ScoopInitializationUnitDescriptorV1 *unit, void *exception);
void *scoop_rt_init_failure(const ScoopInitializationUnitDescriptorV1 *unit);
const ScoopString *scoop_rt_init_cycle_message(const ScoopInitializationUnitDescriptorV1 *unit);

void *scoop_rt_context_try_get(const uint64_t *cell);
void *scoop_rt_context_push(const uint64_t *cell, void *value, const ScoopTypeDescriptor *node_td);
void *scoop_rt_context_snapshot(void);
void *scoop_rt_context_ensure_root(const ScoopTypeDescriptor *task_td);

/* Compiler-published roots that remain live across one outbound native call.
 * Each entry scans one addressable value using a generated recursive scan. */
typedef struct ScoopCallerRootEntry {
    void *base;
    const uint64_t *scan;
} ScoopCallerRootEntry;

typedef struct ScoopCallerRootFrame {
    struct ScoopCallerRootFrame *previous;
    ScoopCallerRootEntry *entries;
    uint64_t count;
} ScoopCallerRootFrame;

/* Canonical regions published by a managed invoke's Direct stackmap location. */
typedef struct ScoopStackRootTable {
    const ScoopCallerRootEntry *entries;
    uint64_t count;
} ScoopStackRootTable;

_Static_assert(sizeof(ScoopStackRootTable) == 16, "stack root table layout");
_Static_assert(_Alignof(ScoopStackRootTable) == 8, "stack root table alignment");

/* Stack-owned scoped borrow. The collector fixes the object before moving. */
typedef struct ScoopPinFrame {
    struct ScoopPinFrame *previous;
    void *object;
} ScoopPinFrame;

void scoop_rt_push_pin_frame(ScoopPinFrame *frame, void *object);
void scoop_rt_pop_pin_frame(ScoopPinFrame *frame);

/* Stack-owned outbound transition record. Generated code treats every field
 * as opaque while the transition is active. */
typedef struct ScoopThreadTransition {
    struct ScoopThreadTransition *previous;
    ScoopCallerRootFrame *caller_roots;
    uintptr_t managed_return_pc;
    uintptr_t managed_stack_pointer;
    uintptr_t managed_frame_pointer;
    uintptr_t managed_stack_low;
    uintptr_t managed_stack_high;
    uint32_t previous_mode;
    uint32_t native_mode;
} ScoopThreadTransition;

void scoop_rt_push_caller_roots(ScoopCallerRootFrame *frame, ScoopCallerRootEntry *entries,
                                uint64_t count);
void scoop_rt_pop_caller_roots(ScoopCallerRootFrame *frame);
void scoop_rt_enter_native_safe(ScoopThreadTransition *transition, uintptr_t managed_stack_low);
void scoop_rt_leave_native_safe(ScoopThreadTransition *transition);
void scoop_rt_enter_native_borrowed(ScoopThreadTransition *transition, uintptr_t managed_stack_low);
void scoop_rt_leave_native_borrowed(ScoopThreadTransition *transition);

typedef _Atomic(void *) ScoopGcPageMapEntry;
extern ScoopGcPageMapEntry scoop_gc_page_map[];

/* Other compiler/runtime ABI declarations that are not part of the native
 * FFI-author surface. */
void scoop_rt_gc_add_root(void **slot);

#endif /* SCOOP_RT_GENERATED_ENTRIES_H */
