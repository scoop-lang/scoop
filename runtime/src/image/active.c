#include <stdio.h>
#include <stdatomic.h>
#include <stdlib.h>

#include "internal.h"

static _Atomic(const ScoopImageRegistry *) active_registry;

const ScoopImageRegistry *scoop_image_active(void) {
    return atomic_load_explicit(&active_registry, memory_order_acquire);
}

static _Noreturn void active_fatal(const char *message) {
    fprintf(stderr, "scoop runtime registry: %s\n", message);
    abort();
}

void scoop_image_publish(const ScoopImageRegistry *registry) {
    const ScoopImageRegistry *old = scoop_image_active();
    if (registry == old) active_fatal("duplicate registry publication");
    for (const ScoopImageRegistry *r = registry; r != old; r = r->previous) {
        if (!r) active_fatal("invalid registry publication");
        for (size_t index = 0; index < r->context_cell_count; index++) {
            const ScoopContextCell *cell = &r->context_cells[index];
            *cell->use->slot_cell = cell->encoded_slot;
        }
    }
    atomic_store_explicit(&active_registry, registry, memory_order_release);
}

void scoop_image_unpublish(void) {
    if (active_registry == NULL) {
        active_fatal("registry shutdown without publication");
    }
    active_registry = NULL;
}

const ScoopImageRegistry *scoop_image_current(void) {
    const ScoopImageRegistry *registry = scoop_image_active();
    if (registry == NULL) {
        active_fatal("operation outside the runtime lifetime");
    }
    return registry;
}

void scoop_image_require_type(const ScoopTypeDescriptor *td) {
    if (scoop_image_type(scoop_image_current(), td) == NULL) {
        active_fatal("operation received an unregistered TypeDescriptor");
    }
}

void scoop_image_require_unit(const ScoopInitializationUnitDescriptorV1 *unit) {
    for (const ScoopImageRegistry *r = scoop_image_current(); r; r = r->previous)
        if (scoop_record_by_address(r, SCOOP_RECORD_UNIT, unit) != NULL) return;
    active_fatal("operation received an unregistered initialization unit");
}
