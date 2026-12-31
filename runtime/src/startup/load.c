/* Resident, explicitly loaded modules. The startup state serializes writers.
 * Native handles are retained as soon as any of their metadata is published. */
#define _POSIX_C_SOURCE 200809L
#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#else
#include <dlfcn.h>
#endif
#include <stdlib.h>
#include <string.h>

#include "../callback.h"
#include "../floating.h"
#include "../image/internal.h"
#include "../thread/internal.h"
#include "internal.h"
#include "scoop_modules.h"
#include "modules.h"

typedef struct ScoopExportV1 {
    const char *name;
    void *address;
} ScoopExportV1;

typedef struct ScoopModuleV1 {
    uint32_t version, metadata, runtime, trace;
#ifdef _WIN32
    int32_t (**binding)(const ScoopImageDescriptorV1 *const *, uint64_t, uint32_t);
#else
    int32_t (*binding)(const ScoopImageDescriptorV1 *const *, uint64_t, uint32_t);
#endif
    const ScoopImageDescriptorV1 *const *images;
    uint64_t count;
    const ScoopExportV1 *exports;
} ScoopModuleV1;

#ifdef _WIN32
static void *open_module(const char *path) {
    int length = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, path, -1, NULL, 0);
    if (!length)
        return NULL;
    wchar_t *wide = scoop_metadata_allocate((size_t)length, sizeof *wide);
    HMODULE handle = NULL;
    if (MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, path, -1, wide, length)) {
        if (strpbrk(path, "/\\:") == NULL) {
            handle = LoadLibraryExW(wide, NULL, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS);
        } else {
            DWORD size = GetFullPathNameW(wide, 0, NULL, NULL);
            if (size) {
                wchar_t *full = scoop_metadata_allocate(size, sizeof *full);
                DWORD written = GetFullPathNameW(wide, size, full, NULL);
                if (written && written < size)
                    handle = LoadLibraryExW(full, NULL, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR |
                                                            LOAD_LIBRARY_SEARCH_DEFAULT_DIRS);
                free(full);
            }
        }
    }
    free(wide);
    return handle;
}

static const ScoopModuleV1 *module_descriptor(void *handle) {
    return (const ScoopModuleV1 *)(uintptr_t)GetProcAddress(handle, "scoop_module_v1");
}

static void close_module(void *handle) { FreeLibrary(handle); }
#else
static void *open_module(const char *path) { return dlopen(path, RTLD_NOW | RTLD_LOCAL); }

static const ScoopModuleV1 *module_descriptor(void *handle) {
    return dlsym(handle, "scoop_module_v1");
}

static void close_module(void *handle) { dlclose(handle); }
#endif

typedef struct Candidate {
    void *handle;
    const ScoopModuleV1 *module;
    ScoopImageRegistry *segment;
} Candidate;

/* Private ODR specializations may have distinct addresses. A short ID
 * must always designate the same exact type across the whole heap. */
static bool compatible_types(const ScoopImageRegistry *segment) {
    const ScoopRecordTable *types = &segment->tables[SCOOP_RECORD_TYPE];
    for (size_t i = 0; i < types->count; i++) {
        const ScoopTypeRegistrationDescriptorV1 *type = types->entries[i].record;
        for (const ScoopImageRegistry *r = segment->previous; r; r = r->previous) {
            const ScoopRecordTable *known = &r->tables[SCOOP_RECORD_TYPE];
            if (!r->type_ids && known->count != 0) return false;
            size_t n =
                scoop_record_address_find(r->type_ids, known->count, type->descriptor->type_id);
            if (n == SIZE_MAX) continue;
            const ScoopRegistrationIdentityV1 *other = known->entries[n].identity;
            if (other->linkage_kind != SCOOP_REGISTRATION_LINKAGE_ODR_V1 ||
                type->registration.linkage_kind != SCOOP_REGISTRATION_LINKAGE_ODR_V1 ||
                !scoop_digest_equal(&type->registration.semantic_id, &other->semantic_id))
                return false;
        }
    }
    return true;
}

static int compare_name(ScoopByteSpanV1 a, ScoopByteSpanV1 b) {
    int order = memcmp(a.data, b.data, a.length < b.length ? a.length : b.length);
    return order ? order : (a.length > b.length) - (a.length < b.length);
}

static int compare_cones(const ScoopConeRecordV1 *a, const ScoopConeRecordV1 *b) {
    int group = compare_name(a->group, b->group);
    return group ? group : compare_name(a->name, b->name);
}

static int compare_roots(const void *left, const void *right) {
    const ScoopModuleV1 *a = ((const Candidate *)left)->module;
    const ScoopModuleV1 *b = ((const Candidate *)right)->module;
    return compare_cones(&a->images[a->count - 1]->cone, &b->images[b->count - 1]->cone);
}

static int32_t classify(const ScoopImageRegistry *registry, const ScoopImageDescriptorV1 *image) {
    for (const ScoopImageRegistry *r = registry; r; r = r->previous) {
        for (size_t i = 0; i < r->image_count; i++) {
            const ScoopImageDescriptorV1 *existing = r->images[i];
            if (existing == image)
                return r->initialization_failed ? SCOOP_APP_INIT_FAILED
                                                : SCOOP_APP_INIT_ALREADY_INITIALIZED;
            if ((existing->prefix.magic != SCOOP_PRIVATE_IMAGE_MAGIC_V1 &&
                 image->prefix.magic != SCOOP_PRIVATE_IMAGE_MAGIC_V1 &&
                 compare_cones(&existing->cone, &image->cone) == 0) ||
                scoop_digest_equal(&existing->cone.identity, &image->cone.identity))
                return SCOOP_MODULE_CONFLICT;
        }
    }
    return SCOOP_APP_INIT_OK;
}

/* dyld may coalesce weak definitions with a previously loaded image,
 * including a sibling in this batch. Only follow newly added tables. */
static void collect_bindings(const ScoopMetadataImageOps *ops, ScoopPlatformMetadataImages *ranges,
                             const ScoopImageDescriptorV1 *image) {
#define INCLUDE_TABLE(field, length)                                                               \
    do {                                                                                           \
        if (!image->length) break;                                                                 \
        if (image->length > SIZE_MAX / sizeof(void *) ||                                           \
            !scoop_image_range_contains(ranges, image->field, image->length * sizeof(void *),      \
                                        _Alignof(void *)))                                         \
            scoop_startup_fatal("invalid module registration table");                              \
        for (uint64_t i = 0; i < image->length; ++i)                                               \
            scoop_startup_include_module(ops, ranges, image->field[i]);                            \
    } while (0)
    INCLUDE_TABLE(static_storages, static_storage_count);
    INCLUDE_TABLE(immortal_objects, immortal_object_count);
    INCLUDE_TABLE(initialization_units, initialization_unit_count);
    INCLUDE_TABLE(type_registrations, type_registration_count);
    INCLUDE_TABLE(callables, callable_count);
#undef INCLUDE_TABLE
}

static int32_t prepare(Candidate *candidate, const ScoopImageRegistry *previous) {
    const ScoopModuleV1 *module = candidate->module;
    const ScoopPlatformBundle *platform = scoop_platform_bundle();
    const ScoopImageDescriptorV1 **added = scoop_metadata_allocate(module->count, sizeof *added);
    size_t count = 0;
    for (size_t i = 0; i < module->count; i++) {
        int32_t status = classify(previous, module->images[i]);
        if (status == SCOOP_APP_INIT_ALREADY_INITIALIZED) continue;
        if (status != SCOOP_APP_INIT_OK) {
            free(added);
            return status;
        }
        added[count++] = module->images[i];
    }
    if (count != 0) {
        ScoopPlatformMetadataImages ranges = {0};
        scoop_startup_collect_modules(platform->metadata_images, &ranges, module->images,
                                      module->count);
        for (size_t i = 0; i < count; i++)
            collect_bindings(platform->metadata_images, &ranges, added[i]);
        ScoopImageRegistry *segment = scoop_image_extend(
            ranges, candidate->handle, previous == NULL ? module->images : added, count, previous);
        candidate->segment = segment;
        scoop_image_validate_code_and_types(segment);
        if (!compatible_types(segment)) {
            free(added);
            return SCOOP_MODULE_CONFLICT;
        }
        scoop_image_validate_storage_and_units(segment);
#ifndef SCOOP_EXPLICIT_FRAMES
        scoop_image_stackmaps(segment, platform->managed_frames);
#endif
    }
    free(added);
    return SCOOP_APP_INIT_OK;
}

/* An @Extern caller can already own an outer managed segment. Preserve its
 * transition and floating-point environment as for any synchronous callback. */
__attribute__((noinline)) static uint32_t call_initializer(uint32_t (*gateway)(void)) {
    ScoopCallbackThreadEntry entry = {0};
    scoop_thread_enter_callback(&entry, scoop_thread_current(), __builtin_frame_address(0));
    uint32_t status = gateway();
    scoop_thread_leave_callback(&entry);
    return status;
}

static int32_t activate(Candidate *batch, size_t count, bool first,
                        const ScoopImageRegistry *head) {
    if (first) scoop_startup_begin(true, batch[0].module->trace);
    ScoopThreadState *owned = first ? NULL : scoop_thread_attach_foreign();
    if (!first) {
        scoop_thread_registry_lock();
        scoop_thread_wait_for_running_world();
    }
    scoop_image_publish(head);
    if (first) {
        scoop_startup_runtime(batch[0].segment);
        owned = scoop_thread_attach_foreign();
    } else {
        scoop_thread_registry_unlock();
    }

    int32_t status = SCOOP_APP_INIT_OK;
    for (size_t i = 0; i < count && status == SCOOP_APP_INIT_OK; i++) {
        ScoopImageRegistry *segment = batch[i].segment;
        if (!segment) continue;
        for (size_t j = 0; j < segment->eager_unit_count; j++) {
            if (call_initializer(segment->eager_units[j]->startup_gateway) != 0) {
                status = SCOOP_APP_INIT_FAILED;
                break;
            }
        }
    }
    if (status == SCOOP_APP_INIT_OK) {
        scoop_callback_publish_exports();
    } else {
        scoop_callback_discard_exports();
        for (size_t i = 0; i < count; i++)
            if (batch[i].segment) batch[i].segment->initialization_failed = true;
    }
    if (owned) scoop_thread_detach_foreign(owned);
    return status;
}

static int32_t load(const char *const *paths, uint64_t count, void **out) {
    if (!paths || !count || count > SIZE_MAX / sizeof(Candidate))
        return SCOOP_APP_INIT_INVALID_ARGUMENT;
    bool first;
    int32_t status = scoop_startup_claim_modules(&first);
    if (status != SCOOP_APP_INIT_OK) return status;
    ScoopFloatEnvironment environment;
    scoop_float_enter(&environment);
    Candidate *batch = scoop_metadata_allocate(count, sizeof *batch);
    bool published = false;
    for (size_t i = 0; i < count; i++) {
        if (!paths[i] || !paths[i][0]) {
            status = SCOOP_APP_INIT_INVALID_ARGUMENT;
            goto finish;
        }
        batch[i].handle = open_module(paths[i]);
        if (!batch[i].handle) {
            status = SCOOP_MODULE_OPEN_ERROR;
            goto finish;
        }
        const ScoopModuleV1 *module = module_descriptor(batch[i].handle);
        if (!module || module->version != 1 ||
            module->metadata != SCOOP_RUNTIME_METADATA_ABI_VERSION_V1 || module->runtime != SCOOP_RUNTIME_ABI_VERSION ||
#ifdef _WIN32
            !module->binding || *module->binding != scoop_rt_init_library ||
#else
            module->binding != scoop_rt_init_library ||
#endif
            !module->count || !module->images ||
            !module->exports) {
            status = SCOOP_MODULE_INCOMPATIBLE;
            goto finish;
        }
        batch[i].module = module;
    }
    qsort(batch, count, sizeof *batch, compare_roots);
    const ScoopImageRegistry *previous = scoop_image_active();
    for (size_t i = 0; i < count; i++) {
        status = prepare(&batch[i], previous);
        if (status != SCOOP_APP_INIT_OK) goto finish;
        if (batch[i].segment) previous = batch[i].segment;
    }
    if (previous != scoop_image_active()) {
        published = true;
        status = activate(batch, count, first, previous);
    }
    if (status == SCOOP_APP_INIT_OK && out) *out = (void *)batch[0].module;

finish:
    for (size_t i = 0; i < count; i++) {
        ScoopImageRegistry *segment = batch[i].segment;
        if (published && segment) continue;
        if (segment) scoop_image_registry_dispose(segment);
        if (batch[i].handle) close_module(batch[i].handle);
    }
    free(batch);
    scoop_float_leave(&environment);
    scoop_startup_finish_modules(first, published, status == SCOOP_APP_INIT_OK);
    return status;
}

int32_t scoop_module_start(const char *const *paths, uint64_t count) {
    return load(paths, count, NULL);
}

int32_t scoop_module_load(const char *path, void **out) {
    if (!out) return SCOOP_APP_INIT_INVALID_ARGUMENT;
    *out = NULL;
    return load(&path, 1, out);
}

void *scoop_module_symbol(void *handle, const char *name) {
    if (!handle || !name) return NULL;
    const ScoopModuleV1 *module = handle;
    for (const ScoopExportV1 *entry = module->exports; entry->name; entry++)
        if (strcmp(name, entry->name) == 0) return entry->address;
    return NULL;
}
