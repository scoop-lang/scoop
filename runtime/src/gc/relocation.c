/* Rewrite roots, remembered slots and live entries before any source retires. */
#include "../gc_binding/object.h"
#include "../gc_binding/scan.h"
#include "../profiling/gc.h"
#include "gc_internal.h"
#include "heap_internal.h"

typedef struct ScoopGcVisitContext {
    bool minor;
#if SCOOP_GC_TRACK_RELOCATION
    bool verify;
#endif
    bool remember_survivors;
} ScoopGcVisitContext;

static bool remains_young(const ScoopGcBlockMeta *block) {
    return block->head->generation == SCOOP_GC_YOUNG && block->retained_young;
}

/* Mark has consumed this frozen graph; only collector relocation changes it. */
static inline void *relocate_frozen_slot(void **slot) {
    void *object = *slot;
    if (object != NULL) {
        void *forwarded = scoop_heap_forwarding_address(object);
        if (forwarded != NULL) {
            *slot = forwarded;
            return forwarded;
        }
    }
    return object;
}

#if SCOOP_GC_TRACK_RELOCATION
static void verify_slot(void **slot, void *raw_context) {
    ScoopGcVisitContext *context = raw_context;
    void *target = *slot;
    if (target == NULL) {
        return;
    }
    ScoopGcBlockMeta *block;
    size_t word;
    if (!scoop_heap_reference_meta(target, &block, &word)) {
        if (!scoop_gc_is_immortal_object_locked(target)) {
            heap_fatal("managed slot points outside the current heap and stable object tables");
        }
        return;
    }
    if (context->minor && block->head->generation == SCOOP_GC_OLD) {
        return;
    }
    void *current = scoop_heap_forward_object(target, block, word);
    if (current != target) {
        heap_fatal("managed slot still points to a forwarded old object");
    }
}
#endif

static void visit_managed_slot(void **slot, void *context) {
#if SCOOP_GC_TRACK_RELOCATION
    if (((ScoopGcVisitContext *)context)->verify) {
        verify_slot(slot, context);
        return;
    }
#else
    (void)context;
#endif
    (void)relocate_frozen_slot(slot);
}

static void visit_survivor_slot(void **slot, void *context) {
    (void)context;
    void *current = relocate_frozen_slot(slot);
    if (current == NULL) {
        return;
    }
    const ScoopGcBlockMeta *target = pointer_block(current);
    if (target != NULL && remains_young(target)) {
        ScoopGcBlockMeta *owner = pointer_block(slot);
        if (!remains_young(owner)) {
            ScoopGcRegion *region = owner->region;
            size_t card = ((uintptr_t)slot - region->base) >> GC_CARD_SHIFT;
            __atomic_store_n(&region->cards[card], 2, __ATOMIC_RELAXED);
            scoop_runtime_record_dirty_card_group(region, card);
        }
    }
}

static void visit_root_region(void *base, const uint64_t *scan, void *context) {
    scoop_gc_scan_descriptor(base, scan, visit_managed_slot, context, 0, UINTPTR_MAX);
}

static void scan_roots(ScoopGcVisitContext *context) {
    scoop_gc_scan_roots((ScoopGcRootVisitor){
        .visit_slot = visit_managed_slot,
        .visit_region = visit_root_region,
        .context = context,
    });
}

static void relocate_live_object(void **entry, void *context) {
    void *object = *entry;
    const uint64_t *scan = scoop_gc_object_scan(object);
    if (scan == NULL) {
        return;
    }
#if SCOOP_GC_TRACK_RELOCATION
    scoop_heap_claim_current_object(object);
#endif
    ScoopGcVisitContext *visit = context;
    ScoopGcSlotVisitor slot = visit->remember_survivors ? visit_survivor_slot : visit_managed_slot;
    scoop_gc_scan_object(object, scan, slot, context);
}

#if SCOOP_GC_TRACK_RELOCATION
static void verify_heap_object(void *object, void *context) {
    const uint64_t *scan = scoop_gc_object_scan(object);
    if (scan == NULL) {
        return;
    }
    if (moved_objects != 0 && !scoop_gc_object_was_scanned_locked(object)) {
        heap_fatal("live object was not visited by retained-set relocation");
    }
    scoop_gc_scan_descriptor(object, scan, visit_managed_slot, context, 0, UINTPTR_MAX);
}
#endif

void scoop_gc_relocate(bool minor, bool has_survivors) {
    if (moved_objects != 0 || has_survivors) {
        uint64_t phase = scoop_gc_monotonic_ns();
        ScoopGcVisitContext relocate = {.minor = minor};
        if (moved_objects != 0) {
            scan_roots(&relocate);
        }
        relocate.remember_survivors = has_survivors;
        ScoopGcSlotVisitor slot = has_survivors ? visit_survivor_slot : visit_managed_slot;
        scoop_gc_update_live(minor, slot, relocate_live_object, &relocate);
        uint64_t ended = scoop_gc_monotonic_ns();
        scoop_gc_heap_state.metrics.update_ns += ended - phase;
        scoop_profile_gc_phase(SCOOP_PROFILE_GC_UPDATE, phase, ended);
    }
#if SCOOP_GC_TRACK_RELOCATION
    bool verify_heap = scoop_gc_stress_move_enabled();
#if defined(SCOOP_GC_VERIFY_HEAP) && SCOOP_GC_VERIFY_HEAP
    verify_heap = true;
#endif
    if (verify_heap) {
        ScoopGcVisitContext verify = {.minor = minor, .verify = true};
        scan_roots(&verify);
        scoop_gc_visit_current_objects_locked(verify_heap_object, &verify);
    }
#endif
#if SCOOP_ENABLE_GC_STRESS
    if (scoop_gc_stress_move_enabled()) {
        scoop_gc_heap_verify_stress_moved_locked();
    }
#endif
}
