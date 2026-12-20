/* Public C interface for Scoop's object model and runtime services.
 * Object layout, rooting and call requirements are defined in
 * docs/specs/SCOOP-RUNTIME-SPEC.md, sections 2 through 4.
 */
#ifndef SCOOP_RT_H
#define SCOOP_RT_H

#include "scoop_runtime_metadata_v1.h"
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
#define SCOOP_RT_NORETURN [[noreturn]]
extern "C" {
#else
#define SCOOP_RT_NORETURN _Noreturn
#endif

/* GC scan-program contract (runtime spec 2.2).
 *
 * The GC finds an object's outgoing references purely through
 * `object_scan`; `type_id` is not interpreted by the GC.
 *
 * `object_scan` points to a sequence of u64 words whose first word
 * selects the kind:
 *
 * - NULL: the object has no outgoing references (String, plain objects
 *   without reference fields, arrays of non-reference elements).
 * - SCOOP_REFS_ARRAY: array object. Words 1..3 are the count offset,
 *   first-element offset, and nonzero element stride. Word 4 is a pointer
 *   (stored as u64) to the nonempty recursive scan program for one element.
 * - SCOOP_REFS_SEQUENCE: composition of independent scans over the same
 *   base. Word 1 is child count N and words 2 .. 2+N are pointers to
 *   recursive child programs.
 * - otherwise the word is a count N (< SCOOP_REFS_SEQUENCE) and the
 *   following N words are the object-relative byte offsets of the
 *   reference fields. Tagged enums use this same fixed-offset form:
 *   each ref-bearing variant has a disjoint slot and inactive slots are
 *   zero, so scanning never reads the tag.
 *
 * A scanned slot must contain null, a GC-heap object start, or a registered
 * immortal object start. Any other value is a malformed managed reference
 * and is fatal. Niche `None` and inactive tagged-enum slots must be null.
 */
#define SCOOP_REFS_ARRAY UINT64_MAX
#define SCOOP_REFS_SEQUENCE (UINT64_MAX - 1)

/* Runtime spec 2.1: 16 bytes. A current object's `gc_word` carries the pin and
 * release-ready flags, exact small-object size and explicit pin registry index. During STW only,
 * an already copied source stores a tagged forwarding address in this word.
 * Mark and large-object sizes live in arena-external metadata.
 * Only compiler-generated constructor publication may set release-ready.
 * Source code must not touch it. TypeDescriptor shape determines each
 * aligned payload offset. */
typedef struct ScoopObjectHeader {
  const ScoopTypeDescriptor *td;
  uint64_t gc_word;
} ScoopObjectHeader;

/* Runtime spec 2.4. Codegen emits string literals as global constants in
 * exactly this layout. */
typedef struct ScoopString {
  ScoopObjectHeader header;
  uint64_t len;
  char data[];
} ScoopString;

/* Runtime spec 2.5 / spec 10.1. Array objects are variable-length:
 * header + element count + padding to the element alignment + inline
 * elements (stride = element layout size, known to codegen; elements
 * of value types are unboxed). `elements` names the minimum-alignment
 * offset; codegen computes the actual aligned data offset. */
typedef struct ScoopArray {
  ScoopObjectHeader header;
  uint64_t size;
  char elements[];
} ScoopArray;

/* Scoop-ABI native allocation can collect. Publish caller/native roots
 * before entry and reload managed references from those roots on return.
 * Generated managed code uses its own inline allocator and slow path. */
void *scoop_rt_alloc(const ScoopTypeDescriptor *td, size_t size);

/* After writing references into managed heap storage, mark the complete
 * destination range before parking or publishing it. This is a GC leaf:
 * no allocation, lock or handshake. Empty ranges never access destination. */
void scoop_rt_gc_write_barrier(const void *destination, size_t bytes);

/* Compiler GC leaf. The mapping and card index come from the published page map. */
void scoop_runtime_record_dirty_card_group(void *region, size_t card_index);

/* Core stdio calls run in NativeSafe. The caller keeps the byte range stable
 * until return and supplies a nonnegative length. The writes use C stdio
 * buffering and have no language-level error result (runtime spec 6). */
void scoop_rt_stdout_write(const uint8_t *bytes, int64_t length);
void scoop_rt_stderr_write(const uint8_t *bytes, int64_t length);
void scoop_rt_flush_stdout(void);

/* Bounded NoGC reads on a valid UTF-8 String. Both indices count bytes.
 * byte_at returns the signed byte stored at the index. character_at_byte
 * requires a scalar boundary and reads one scalar. Invalid bounds are fatal. */
int64_t scoop_rt_string_byte_length_leaf(const ScoopString *value);
int8_t scoop_rt_string_byte_at_leaf(const ScoopString *value, int64_t index);
uint32_t scoop_rt_string_character_at_byte_leaf(const ScoopString *value, int64_t index);

/* String and primitive operations used by ordinary scoop.core declarations. */
int64_t scoop_rt_string_compare(const ScoopString *a, const ScoopString *b);

/* Language termination flushes stdio in NativeSafe before ending the process.
 * Nothing retains its reference carrier; this function never returns it. */
SCOOP_RT_NORETURN void *scoop_rt_exit(int32_t code);
SCOOP_RT_NORETURN void scoop_rt_trap(const char *message);

/* Checked core collection growth cannot represent another Long element. */
SCOOP_RT_NORETURN void scoop_rt_allocation_overflow(void);

/* Count an exact receiver type in an explicitly instrumented program. */
void scoop_rt_record_receiver(uint64_t site, const ScoopTypeDescriptor *td);

/* Test a non-null object's descriptor against a target type (runtime spec 2.2).
 * The subtype relation covers class and interface inheritance, the bottom
 * type and function parameter/result variance. */
bool scoop_rt_is_instance(const void *obj, const ScoopTypeDescriptor *td);

/* Exact interface query on an actual object's descriptor. Returns immutable
 * metadata, or NULL on failure. A matching empty interface still has an entry. */
const ScoopItableEntryV1 *scoop_rt_itable_find(
    const ScoopTypeDescriptor *obj_td, const ScoopTypeDescriptor *iface_td);

/* Return the slots for an interface guaranteed by the compiled call site.
 * A missing entry is an invalid dispatch. Use itable_find for a query. */
const void *const *scoop_rt_itable_lookup(const ScoopTypeDescriptor *obj_td,
                                          const ScoopTypeDescriptor *iface_td);

/* Register a native host thread across callbacks (runtime spec 3.5 / 7).
 * True creates an owned, native-safe attachment. False borrows an existing
 * one. Only its owner may detach, after all managed entries have returned.
 * POSIX also detaches an owned attachment on normal thread exit. */
bool scoop_rt_attach_foreign_thread(void);
void scoop_rt_detach_foreign_thread(void);

/* Scoop-ABI native roots (runtime spec 4.2). A native function that
 * keeps direct managed references across an allocation/collection stores
 * them in caller-owned slots, pushes one frame, then reloads the slots after
 * every such runtime entry. Frames are thread-local and strictly LIFO;
 * push/pop themselves never allocate or trigger GC. */
typedef struct ScoopNativeRootFrame {
  struct ScoopNativeRootFrame *previous;
  void ***slots; /* array of addresses of managed-reference slots */
  uint64_t count;
} ScoopNativeRootFrame;

/* Addressable inline values held by managed runtime or Scoop-ABI native C
 * code use a distinct recursive-region root chain. The scan is relative to
 * `base`; unlike object TypeDescriptor scans, it contains no implicit object
 * header offset. */
typedef struct ScoopNativeRegionRootEntry {
  void *base;
  const uint64_t *scan;
} ScoopNativeRegionRootEntry;

typedef struct ScoopNativeRegionRootFrame {
  struct ScoopNativeRegionRootFrame *previous;
  ScoopNativeRegionRootEntry *entries;
  uint64_t count;
} ScoopNativeRegionRootFrame;

void scoop_rt_push_native_roots(ScoopNativeRootFrame *frame, void ***slots, uint64_t count);
void scoop_rt_pop_native_roots(ScoopNativeRootFrame *frame);
void scoop_rt_push_native_region_roots(ScoopNativeRegionRootFrame *frame,
                                       ScoopNativeRegionRootEntry *entries, uint64_t count);
void scoop_rt_pop_native_region_roots(ScoopNativeRegionRootFrame *frame);

/* pin / unpin (runtime spec 3.4): amortized O(1) pin and O(1) unpin, with
 * one counted registration per object. Each pin needs a matching unpin.
 * Both return the object address; copying a pointer adds no ownership. */
const void *scoop_rt_pin(const void *obj);
const void *scoop_rt_unpin(const void *obj);

/* Internal coroutine frames with address-observed locals must not move.
 * This operation does not establish a root or a counted pin. */
void scoop_rt_stabilize_frame(const void *frame);

/* Each nonzero handle owns one strong root until release (runtime spec 3.4).
 * The collector updates its slot when the object moves. Resolve and release
 * return the current address; a caller keeping it across GC must root it.
 * Zero maps to NULL. A stale nonzero handle is fatal. */
uint64_t scoop_rt_get_handle(const void *obj);
const void *scoop_rt_release_handle(uint64_t handle);
const void *scoop_rt_resolve_handle(uint64_t handle);

/* GC-free external pressure hint; no collection, roots, or thread state. */
void scoop_rt_gc_adjust_pressure(int64_t delta);

/* Managed foreign-callback gateway (runtime spec 4.3 and 9.4). The generated
 * adapter roots its live arguments at safepoints. The exception_out slot is
 * not a root: write the Throwable after cleanup and return THREW without a
 * safepoint. The gateway takes a handle before leaving managed execution. */
typedef uint64_t (*ScoopForeignCallbackAdapter)(const void *closure, const void *snapshot,
                                                void *result_storage,
                                                const void *const *argument_storage,
                                                void **exception_out);

enum {
  SCOOP_FOREIGN_CALLBACK_REUSABLE = 0,
  SCOOP_FOREIGN_CALLBACK_ONE_SHOT = 1,
};

enum {
  SCOOP_FOREIGN_CALLBACK_REGISTERED = 0,
  SCOOP_FOREIGN_CALLBACK_ACTIVE = 1,
  SCOOP_FOREIGN_CALLBACK_COMPLETED = 2,
  SCOOP_FOREIGN_CALLBACK_FAILED = 3,
};

enum {
  SCOOP_FOREIGN_CALLBACK_RETURNED = 0,
  SCOOP_FOREIGN_CALLBACK_THREW = 1,
};

void scoop_callback_runtime_init(void);
/* Registration retains the closure and task context and returns one owned
 * callback context. Balance each retain with a release. One-shot invocation
 * consumes one owner: retain a separate observer before handing it off if
 * the registering thread will later query state or failure. */
void *scoop_runtime_callback_register(const void *closure, ScoopForeignCallbackAdapter adapter,
                                      const void *signature_descriptor, uint32_t mode);
void *scoop_runtime_callback_retain(void *context);
void scoop_runtime_callback_release(void *context);
uint32_t scoop_runtime_callback_state(void *context);
/* With the context kept alive, returns the first thrown exception or NULL. */
const void *scoop_runtime_callback_failure(void *context);
/* The gateway attaches foreign threads for the duration of the call. The
 * signature must match registration and the storage must match the adapter. */
uint32_t scoop_runtime_callback_invoke(void *context, const void *signature_descriptor,
                                       void *result_storage, const void *const *argument_storage);
uint64_t scoop_runtime_callback_debug_live_count(void);
uint64_t scoop_runtime_callback_debug_owner_count(void *context);
uint64_t scoop_runtime_callback_debug_active_count(void *context);

/* NativeBorrowedEntry used by Scoop-ABI native implementations after their
 * caller/native root frames have been published. It never captures a C frame
 * as a managed anchor. */
void scoop_runtime_gc_collect(void);

/* NativeSafe core calls. A range update never initiates a collection. */
typedef struct ScoopGcNurseryState {
  int64_t min_mib;
  int64_t max_mib;
  uint64_t target_bytes;
  uint64_t effective_floor_bytes;
  uint64_t nursery_allocated_bytes;
  uint64_t minor_collections;
  uint64_t minor_pause_nanos;
} ScoopGcNurseryState;

bool scoop_rt_gc_set_nursery_range(int64_t min_mib, int64_t max_mib);
ScoopGcNurseryState scoop_rt_gc_nursery_state(void);

/* Count allocated GC objects, including unreachable objects awaiting
 * reclamation. Used by tests and diagnostics. */
uint64_t scoop_rt_gc_stats(void);

#define SCOOP_GC_MAX_WORKERS 16

typedef struct ScoopGcMetrics {
  uint64_t minor_collections;
  uint64_t full_collections;
  uint64_t promotion_fallbacks;
  uint64_t allocated_bytes;
  uint64_t nursery_allocated_bytes;
  uint64_t promoted_bytes;
  uint64_t dirty_cards;
  uint64_t old_reference_slots;
  uint64_t root_slots;
  uint64_t traced_objects;
  uint64_t pause_ns;
  uint64_t maximum_pause_ns;
  uint64_t heap_committed_bytes;
  uint64_t region_count;
  uint64_t large_mapping_count;
  uint64_t mapped_bytes;
  uint64_t discard_calls;
  uint64_t discard_failures;
  uint64_t discarded_bytes;
  uint64_t unmapped_bytes;
  uint64_t current_rss_bytes;
  uint64_t peak_rss_bytes;
  uint64_t stop_wait_ns;
  uint64_t root_scan_ns;
  uint64_t remembered_scan_ns;
  uint64_t mark_ns;
  uint64_t plan_ns;
  uint64_t copy_ns;
  uint64_t update_ns;
  uint64_t reclaim_ns;
  uint64_t vm_return_ns;
  uint64_t last_mark_workers;
  uint64_t parallel_collections;
  uint64_t worker_creation_failures;
  uint64_t mark_reference_slots;
  uint64_t mark_tasks;
  uint64_t array_tasks;
  uint64_t stolen_tasks;
  uint64_t worker_cpu_ns[SCOOP_GC_MAX_WORKERS];
  uint64_t worker_marked_objects[SCOOP_GC_MAX_WORKERS];
  uint64_t region_mappings;
  uint64_t empty_region_count;
  uint64_t last_full_source_regions;
  uint64_t last_full_target_regions;
  uint64_t last_full_pin_blocked_regions;
} ScoopGcMetrics;

/* Diagnostic snapshot; counters never control program validity. */
void scoop_rt_gc_debug_metrics(ScoopGcMetrics *result);

/* Test hook: number of active ordinary blocks and large mappings. */
uint64_t scoop_rt_gc_debug_block_count(void);
uint64_t scoop_rt_gc_debug_last_moved_count(void);
uint64_t scoop_rt_gc_debug_allocation_size(const void *obj);

/* Test hook: number of registered global/external roots. */
uint64_t scoop_rt_gc_debug_root_count(void);

/* Test hook: whether a pointer is the start of a currently allocated object. */
bool scoop_rt_gc_debug_is_allocated(const void *obj);

/* Test hook: number of slots in the current thread's native-root chain. */
uint64_t scoop_rt_gc_debug_native_root_count(void);

/* Thread-registry test hooks. The attached native thread's reserved stack
 * range includes the low address and excludes the high address. */
enum {
  SCOOP_THREAD_DEBUG_NATIVE_SAFE = 0,
  SCOOP_THREAD_DEBUG_MANAGED = 1,
  SCOOP_THREAD_DEBUG_NATIVE_BORROWED = 2,
  SCOOP_THREAD_DEBUG_PARKED = 3,
  SCOOP_THREAD_DEBUG_COLLECTOR = 4,
  SCOOP_THREAD_DEBUG_DETACHING = 5,
};

bool scoop_rt_thread_debug_is_attached(void);
uint32_t scoop_rt_thread_debug_mode(void);
uint64_t scoop_rt_thread_debug_count(void);
uintptr_t scoop_rt_thread_debug_stack_low(void);
uintptr_t scoop_rt_thread_debug_stack_high(void);
void scoop_rt_thread_debug_enter_managed(uintptr_t managed_stack_boundary);
void scoop_rt_thread_debug_leave_managed(void);
uint64_t scoop_rt_thread_debug_gc_epoch(void);
uint64_t scoop_rt_thread_debug_last_gc_parked_count(void);
uint64_t scoop_rt_thread_debug_last_gc_native_safe_count(void);
uint64_t scoop_rt_thread_debug_caller_root_count(void);
uint64_t scoop_rt_thread_debug_transition_depth(void);

/* Read-only raw process arguments, available during eager initialization. */
int32_t scoop_rt_program_argc(void);
const char *scoop_rt_program_argv(int32_t index);
uint64_t scoop_rt_c_string_length(const char *pointer);

#undef SCOOP_RT_NORETURN

#ifdef __cplusplus
}
#endif

#endif /* SCOOP_RT_H */
