/* M13 managed foreign-callback token registry and invocation gateway. */
#include "platform/primitives.h"
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

#include "callback.h"
#include "gc_binding.h"
#include "scoop_rt.h"
#include "thread.h"

/* Keep cookies below bit 47 so integer -> pointer -> integer round-trips as a
 * canonical userspace address on the supported 64-bit POSIX targets. */
#if UINTPTR_MAX == UINT64_MAX
#define CALLBACK_SLOT_BITS 24
#define CALLBACK_GENERATION_BITS 23
#else
#define CALLBACK_SLOT_BITS 16
#define CALLBACK_GENERATION_BITS 16
#endif
#define CALLBACK_SLOT_MASK ((UINT64_C(1) << CALLBACK_SLOT_BITS) - 1)
#define CALLBACK_GENERATION_MAX ((UINT32_C(1) << CALLBACK_GENERATION_BITS) - 1)
#define ACTIVE_BITS (64 - CALLBACK_GENERATION_BITS)
#define ACTIVE_MASK ((UINT64_C(1) << ACTIVE_BITS) - 1)

_Static_assert(CALLBACK_SLOT_BITS + CALLBACK_GENERATION_BITS <= sizeof(uintptr_t) * 8, "cookie width");

typedef struct ScoopCallbackToken {
    const void *signature;
    ScoopForeignCallbackAdapter adapter;
    ScoopCallbackRoots roots;
    uint64_t failure_handle;
    uint64_t owners;
    uint32_t next_free;
    uint32_t generation;
    bool exported;
    atomic_bool export_ready;
    struct ScoopCallbackToken *next_export;
    bool one_shot;
    bool one_shot_claimed;
    bool live;
} ScoopCallbackToken;

/* A row spans 128 bytes, separating writers on both ARM64 and x86-64.
 * Pack adjacent slots into its columns to avoid padding every counter. */
enum { LEASE_LANES = 8, GROUP_SIZE = 16 };
typedef _Atomic(uint64_t) LeaseWord;
typedef struct ScoopCallbackGroup {
    _Alignas(128) LeaseWord leases[LEASE_LANES][GROUP_SIZE];
    ScoopCallbackToken tokens[GROUP_SIZE];
} ScoopCallbackGroup;

typedef struct CallbackLease {
    ScoopCallbackToken *token;
    LeaseWord *counter;
} CallbackLease;

static ScoopPlatformMutex callback_lock = SCOOP_PLATFORM_MUTEX_INIT;

/* Block k holds one-based groups [2^k, 2^(k+1)). Registration grows the
 * table without moving published slots or their embedded roots. */
static _Atomic(ScoopCallbackGroup *) callback_blocks[CALLBACK_SLOT_BITS];
static uint32_t callback_slots;
static uint32_t callback_free;
static uint64_t callback_live_count;
static bool callback_initialized;
static bool callback_shutting_down;
static ScoopCallbackToken *pending_exports;

static _Noreturn void callback_fatal(const char *message) {
    fprintf(stderr, "scoop callback: %s\n", message);
    abort();
}

static void lock_callbacks(void) {
    if (scoop_runtime_platform_mutex_lock(&callback_lock) != 0) {
        callback_fatal("failed to lock callback registry");
    }
}

static void unlock_callbacks(void) {
    if (scoop_runtime_platform_mutex_unlock(&callback_lock) != 0) {
        callback_fatal("failed to unlock callback registry");
    }
}

static uintptr_t encode_cookie(uint32_t slot, uint32_t generation) {
    return ((uintptr_t)generation << CALLBACK_SLOT_BITS) | slot;
}

static uint32_t cookie_slot(void *context) {
    uintptr_t cookie = (uintptr_t)context;
    uint32_t slot = (uint32_t)(cookie & CALLBACK_SLOT_MASK);
    uintptr_t generation = cookie >> CALLBACK_SLOT_BITS;
    if (slot == 0 || generation == 0 || generation > CALLBACK_GENERATION_MAX) {
        callback_fatal("invalid or stale callback cookie");
    }
    return slot;
}

static unsigned block_index(uint32_t group) {
    return 31u - (unsigned)__builtin_clz(group);
}

static ScoopCallbackGroup *lookup_group(uint32_t slot) {
    uint32_t group = (slot - 1) / GROUP_SIZE + 1;
    unsigned block = block_index(group);
    ScoopCallbackGroup *base = atomic_load_explicit(&callback_blocks[block], memory_order_acquire);
    return base == NULL ? NULL : &base[group - (UINT32_C(1) << block)];
}

static ScoopCallbackToken *lookup_slot(uint32_t slot) {
    return &lookup_group(slot)->tokens[(slot - 1) % GROUP_SIZE];
}

static ScoopCallbackToken *require_cookie_locked(void *context) {
    uint32_t slot = cookie_slot(context);
    if (slot > callback_slots) {
        callback_fatal("invalid or stale callback cookie");
    }
    ScoopCallbackToken *token = lookup_slot(slot);
    if (!token->live || token->generation != ((uintptr_t)context >> CALLBACK_SLOT_BITS)) {
        callback_fatal("invalid or stale callback cookie");
    }
    return token;
}

static uint32_t allocate_slot_locked(void) {
    if (callback_free != 0) {
        uint32_t slot = callback_free;
        ScoopCallbackToken *token = lookup_slot(slot);
        callback_free = token->next_free;
        token->generation++;
        return slot;
    }
    if (callback_slots == CALLBACK_SLOT_MASK) {
        callback_fatal("callback cookie slots exhausted");
    }
    uint32_t slot = ++callback_slots;
    uint32_t group = (slot - 1) / GROUP_SIZE + 1;
    if ((slot - 1) % GROUP_SIZE == 0 && (group & (group - 1)) == 0) {
        ScoopCallbackGroup *block = scoop_runtime_platform_aligned_allocate(
            _Alignof(ScoopCallbackGroup), (size_t)group * sizeof *block);
        if (block == NULL) {
            callback_fatal("out of memory growing callback registry");
        }
        /* A malformed cookie can probe any lease word in a published block. */
        for (uint32_t i = 0; i < group; ++i) {
            for (unsigned lane = 0; lane < LEASE_LANES; ++lane) {
                for (unsigned offset = 0; offset < GROUP_SIZE; ++offset) {
                    atomic_init(&block[i].leases[lane][offset], 0);
                }
            }
        }
        atomic_store_explicit(&callback_blocks[block_index(group)], block, memory_order_release);
    }
    lookup_slot(slot)->generation = 1;
    return slot;
}

/* A nonzero generation admits fast claims. Clearing it serializes both
 * claim and return with the registry lock. The total is exact when the
 * last lane closes: earlier lanes cannot change until the lock is released. */
static uint64_t close_locked(uint32_t slot) {
    ScoopCallbackGroup *group = lookup_group(slot);
    uint64_t total = 0;
    for (unsigned lane = 0; lane < LEASE_LANES; ++lane) {
        LeaseWord *word = &group->leases[lane][(slot - 1) % GROUP_SIZE];
        total += atomic_fetch_and_explicit(word, ACTIVE_MASK, memory_order_acq_rel) & ACTIVE_MASK;
    }
    return total;
}

static void publish_locked(uint32_t slot, uint32_t generation) {
    ScoopCallbackGroup *group = lookup_group(slot);
    for (unsigned lane = 0; lane < LEASE_LANES; ++lane) {
        LeaseWord *word = &group->leases[lane][(slot - 1) % GROUP_SIZE];
        uint64_t count = atomic_load_explicit(word, memory_order_relaxed);
        atomic_store_explicit(word, ((uint64_t)generation << ACTIVE_BITS) | count,
                              memory_order_release);
    }
}

static uint64_t active_count_locked(uint32_t slot, const ScoopCallbackToken *token) {
    uint64_t count = close_locked(slot);
    if (!token->one_shot && token->owners != 0 && !callback_shutting_down) {
        publish_locked(slot, token->generation);
    }
    return count;
}

static void finalize_locked(uint32_t slot, ScoopCallbackToken *token) {
    if (!token->live || token->owners != 0) {
        callback_fatal("attempted to finalize an active callback token");
    }
    scoop_gc_remove_callback_roots(&token->roots);
    if (token->failure_handle != 0) {
        (void)scoop_rt_release_handle(token->failure_handle);
    }
    token->live = false;
    callback_live_count--;
    if (token->generation != CALLBACK_GENERATION_MAX) {
        token->next_free = callback_free;
        callback_free = slot;
    }
}

void scoop_callback_runtime_init(void) {
    uintptr_t round_trip_probe = encode_cookie(CALLBACK_SLOT_MASK, CALLBACK_GENERATION_MAX);
    if ((uintptr_t)(void *)round_trip_probe != round_trip_probe) {
        callback_fatal("callback cookie does not round-trip through void pointer");
    }
    lock_callbacks();
    if (callback_initialized || callback_slots != 0 || callback_live_count != 0) {
        callback_fatal("callback runtime initialized more than once");
    }
    callback_initialized = true;
    unlock_callbacks();
}

ScoopCallbackShutdownCounts scoop_callback_prepare_shutdown(void) {
    lock_callbacks();
    if (!callback_initialized || callback_shutting_down) {
        callback_fatal("callback shutdown entered from an invalid state");
    }
    callback_shutting_down = true;
    ScoopCallbackShutdownCounts counts = {0};
    for (uint32_t slot = 1; slot <= callback_slots; slot++) {
        ScoopCallbackToken *token = lookup_slot(slot);
        if (!token->live) {
            continue;
        }
        uint64_t active = close_locked(slot);
        if (active > UINT64_MAX - counts.active) {
            callback_fatal("callback active count overflow");
        }
        counts.active += active;
        if (token->exported && active == 0) {
            token->owners--;
            if (token->owners == 0)
                finalize_locked(slot, token);
        }
        counts.owned_tokens += token->owners != 0;
    }
    unlock_callbacks();
    return counts;
}

void *scoop_runtime_callback_register(const void *closure, ScoopForeignCallbackAdapter adapter,
                                      const void *signature_descriptor, uint32_t mode) {
    if (closure == NULL || adapter == NULL || signature_descriptor == NULL ||
        (mode != SCOOP_FOREIGN_CALLBACK_REUSABLE && mode != SCOOP_FOREIGN_CALLBACK_ONE_SHOT)) {
        callback_fatal("invalid callback registration");
    }
    const void *snapshot = scoop_rt_context_snapshot();
    lock_callbacks();
    if (!callback_initialized || callback_shutting_down) {
        callback_fatal("callback registration after shutdown began");
    }
    uint32_t slot = allocate_slot_locked();
    ScoopCallbackToken *token = lookup_slot(slot);
    token->signature = signature_descriptor;
    token->adapter = adapter;
    scoop_gc_add_callback_roots(&token->roots, closure, snapshot);
    token->failure_handle = 0;
    token->owners = 1;
    token->exported = false;
    token->one_shot = mode == SCOOP_FOREIGN_CALLBACK_ONE_SHOT;
    token->one_shot_claimed = false;
    token->live = true;
    callback_live_count++;
    uintptr_t cookie = encode_cookie(slot, token->generation);
    if (!token->one_shot) {
        publish_locked(slot, token->generation);
    }
    unlock_callbacks();
    return (void *)cookie;
}

/* The generated binder transfers one freshly-created reusable registration.
 * The entry address and its cookie are published only after this call. */
void scoop_runtime_callback_bind_export(void *context) {
    lock_callbacks();
    ScoopCallbackToken *token = require_cookie_locked(context);
    if (token->one_shot || token->exported || token->owners != 1)
        callback_fatal("invalid export registration");
    token->exported = true;
    atomic_init(&token->export_ready, false);
    token->next_export = pending_exports;
    pending_exports = token;
    unlock_callbacks();
}

void scoop_callback_publish_exports(void) {
    lock_callbacks();
    while (pending_exports != NULL) {
        ScoopCallbackToken *token = pending_exports;
        pending_exports = token->next_export;
        atomic_store_explicit(&token->export_ready, true, memory_order_release);
    }
    unlock_callbacks();
}

void scoop_callback_discard_exports(void) {
    lock_callbacks();
    pending_exports = NULL;
    unlock_callbacks();
}

void *scoop_runtime_callback_retain(void *context) {
    lock_callbacks();
    ScoopCallbackToken *token = require_cookie_locked(context);
    if (token->owners == UINT64_MAX) {
        callback_fatal("callback ownership count overflow");
    }
    token->owners++;
    unlock_callbacks();
    return context;
}

void scoop_runtime_callback_release(void *context) {
    lock_callbacks();
    ScoopCallbackToken *token = require_cookie_locked(context);
    if (token->owners == 0) {
        callback_fatal("callback ownership underflow");
    }
    if (--token->owners == 0) {
        uint32_t slot = cookie_slot(context);
        if (close_locked(slot) == 0) {
            finalize_locked(slot, token);
        }
    }
    unlock_callbacks();
}

uint32_t scoop_runtime_callback_state(void *context) {
    lock_callbacks();
    ScoopCallbackToken *token = require_cookie_locked(context);
    uint32_t state;
    if (token->failure_handle != 0) {
        state = SCOOP_FOREIGN_CALLBACK_FAILED;
    } else if (active_count_locked(cookie_slot(context), token) != 0) {
        state = SCOOP_FOREIGN_CALLBACK_ACTIVE;
    } else if (token->one_shot_claimed) {
        state = SCOOP_FOREIGN_CALLBACK_COMPLETED;
    } else {
        state = SCOOP_FOREIGN_CALLBACK_REGISTERED;
    }
    unlock_callbacks();
    return state;
}

const void *scoop_runtime_callback_failure(void *context) {
    lock_callbacks();
    ScoopCallbackToken *token = require_cookie_locked(context);
    uint64_t failure = token->failure_handle;
    unlock_callbacks();
    return failure == 0 ? NULL : scoop_rt_resolve_handle(failure);
}

static CallbackLease acquire_lease(void *context, const void *signature, unsigned lane) {
    uint32_t slot = cookie_slot(context);
    ScoopCallbackGroup *group = lookup_group(slot);
    if (group == NULL) {
        callback_fatal("invalid or stale callback cookie");
    }
    unsigned offset = (slot - 1) % GROUP_SIZE;
    LeaseWord *counter = &group->leases[lane][offset];
    uintptr_t generation = (uintptr_t)context >> CALLBACK_SLOT_BITS;
    uint64_t word = atomic_load_explicit(counter, memory_order_relaxed);
    while ((word >> ACTIVE_BITS) == generation) {
        if ((word & ACTIVE_MASK) == ACTIVE_MASK) {
            callback_fatal("callback active count overflow");
        }
        if (atomic_compare_exchange_weak_explicit(counter, &word, word + 1, memory_order_acquire,
                                                  memory_order_relaxed)) {
            /* Publication protects the immutable registration fields. The
             * captured objects still require the managed entry handshake. */
            ScoopCallbackToken *token = &group->tokens[offset];
            if (token->signature != signature) {
                callback_fatal("callback signature descriptor mismatch");
            }
            return (CallbackLease){token, counter};
        }
    }

    lock_callbacks();
    if (!callback_initialized || callback_shutting_down) {
        callback_fatal("callback invocation after shutdown began");
    }
    ScoopCallbackToken *token = require_cookie_locked(context);
    if (token->signature != signature) {
        callback_fatal("callback signature descriptor mismatch");
    }
    if (token->one_shot) {
        if (token->one_shot_claimed || token->owners == 0) {
            callback_fatal("one-shot callback invoked more than once");
        }
        token->one_shot_claimed = true;
        token->owners--;
    }
    /* An exact state query may have reopened this lane while we waited. */
    uint64_t previous = atomic_fetch_add_explicit(counter, 1, memory_order_relaxed);
    if ((previous & ACTIVE_MASK) == ACTIVE_MASK) {
        callback_fatal("callback active count overflow");
    }
    unlock_callbacks();
    return (CallbackLease){token, counter};
}

static void release_lease(void *context, CallbackLease lease, uint64_t failure) {
    if (failure == 0) {
        uint64_t word = atomic_load_explicit(lease.counter, memory_order_relaxed);
        while ((word >> ACTIVE_BITS) != 0) {
            if (atomic_compare_exchange_weak_explicit(lease.counter, &word, word - 1,
                                                      memory_order_release, memory_order_relaxed)) {
                return;
            }
        }
    }
    lock_callbacks();
    ScoopCallbackToken *token = lease.token;
    if (failure != 0 && token->failure_handle == 0) {
        token->failure_handle = failure;
        failure = 0;
    }
    uint64_t previous = atomic_fetch_sub_explicit(lease.counter, 1, memory_order_acq_rel);
    if ((previous & ACTIVE_MASK) == 0) {
        callback_fatal("callback active count underflow");
    }
    if (token->owners == 0 && (previous & ACTIVE_MASK) == 1) {
        uint32_t slot = cookie_slot(context);
        if (close_locked(slot) == 0) {
            finalize_locked(slot, token);
        }
    }
    unlock_callbacks();
    if (failure != 0) {
        (void)scoop_rt_release_handle(failure);
    }
}

uint32_t scoop_runtime_callback_invoke(void *context, const void *signature_descriptor,
                                       void *result_storage, const void *const *argument_storage) {
    ScoopThreadState *current = scoop_thread_current();
    unsigned lane = current == NULL ? 0 : current->callback_lane % LEASE_LANES;
    CallbackLease lease = acquire_lease(context, signature_descriptor, lane);
    if (lease.token->exported && !atomic_load_explicit(&lease.token->export_ready, memory_order_acquire))
        callback_fatal("C export invoked before initialization completed");
    ScoopThreadState *owned_attachment = current == NULL ? scoop_thread_attach_foreign() : NULL;
    ScoopCallbackThreadEntry entry;
    entry.thread = NULL;
    /* This C gateway frame is the exclusive upper bound of the callback's
     * managed segment; do not approximate it with a local-variable address. */
    scoop_thread_enter_callback(&entry, current, __builtin_frame_address(0));

    /* The lease keeps both roots registered. Read them after the handshake
     * and pass them directly to the adapter, which relocates its live
     * arguments from the entry poll on. C never reuses the old addresses. */
    void *exception = NULL;
    uint64_t status = lease.token->adapter(lease.token->roots.closure, lease.token->roots.snapshot,
                                           result_storage, argument_storage, &exception);
    uint64_t failure_handle = 0;
    if (status == SCOOP_FOREIGN_CALLBACK_THREW) {
        if (lease.token->exported)
            callback_fatal("uncaught exception in a C export");
        if (exception == NULL) {
            callback_fatal("callback adapter reported an empty exception");
        }
        /* No safepoint from the adapter's final store through this NoGC
         * handoff. Leaving managed execution may allow immediate relocation. */
        failure_handle = scoop_rt_get_handle(exception);
    } else if (status != SCOOP_FOREIGN_CALLBACK_RETURNED) {
        callback_fatal("callback adapter returned an invalid status");
    }
    scoop_thread_leave_callback(&entry);

    release_lease(context, lease, failure_handle);
    if (owned_attachment != NULL) {
        scoop_thread_detach_foreign(owned_attachment);
    }
    return status;
}

uint64_t scoop_runtime_callback_debug_live_count(void) {
    lock_callbacks();
    uint64_t count = callback_live_count;
    unlock_callbacks();
    return count;
}

uint64_t scoop_runtime_callback_debug_owner_count(void *context) {
    lock_callbacks();
    ScoopCallbackToken *token = require_cookie_locked(context);
    uint64_t count = token->owners;
    unlock_callbacks();
    return count;
}

uint64_t scoop_runtime_callback_debug_active_count(void *context) {
    lock_callbacks();
    ScoopCallbackToken *token = require_cookie_locked(context);
    uint64_t count = active_count_locked(cookie_slot(context), token);
    unlock_callbacks();
    return count;
}
