#define _POSIX_C_SOURCE 200809L
#include <inttypes.h>
#include <stdatomic.h>
#include <stdio.h>

#include "callback.h"
#include "eh_internal.h"
#include "floating.h"
#include "gc.h"
#include "profiling.h"
#include "gc_binding/internal.h"
#include "stack_trace.h"
#include "startup/internal.h"
#include "thread.h"

#include "string_descriptor.h"
#include "startup/metrics.h"

/* Only the successful CAS owner writes the report. Terminal acquire loads make
 * its native bytes visible without a lock or any managed object reference. */
enum { APP_UNINITIALIZED, APP_INITIALIZING, APP_READY, APP_FAILED };
static _Atomic(uint32_t) app_state;
static ScoopAppError app_error;

static atomic_flag program_started = ATOMIC_FLAG_INIT;
/* The registry borrows these ranges until program shutdown or process exit. */
static int32_t program_argc;
static const char *const *program_argv;

int32_t scoop_rt_program_argc(void) { return program_argc; }

const char *scoop_rt_program_argv(int32_t index) {
    return index >= 0 && index < program_argc ? program_argv[index] : NULL;
}

typedef enum StartupKind { STARTUP_PROGRAM, STARTUP_NATIVE_APP } StartupKind;
typedef struct StartupEntry {
    StartupKind kind;
    union {
        const ScoopRootEntryDescriptorV1 *program;
        const ScoopNativeAppEntryDescriptorV1 *native_app;
    } root;
} StartupEntry;
typedef struct StartupResult {
    ScoopImageRegistry *registry;
    const ScoopInitializationUnitDescriptorV1 *failed_unit;
    ScoopThreadState *owned_attachment;
} StartupResult;

void scoop_startup_begin(bool host, uint32_t enable_stack_trace) {
    (void)host;
    if (atomic_flag_test_and_set_explicit(&program_started, memory_order_relaxed))
        scoop_startup_fatal("program runtime may only be started once");
#ifdef SCOOP_EXPLICIT_FRAMES
    (void)enable_stack_trace;
#else
    scoop_stack_trace_enabled = enable_stack_trace != 0;
#endif
#ifdef _WIN32
    if (host)
        scoop_trace_use_native_host();
#endif
    scoop_profile_initialize();
}

void scoop_startup_runtime(const ScoopImageRegistry *registry) {
    if (scoop_image_type(registry, SCOOP_STRING_DESCRIPTOR) == NULL ||
        SCOOP_STRING_DESCRIPTOR->instance_shape.instance_kind != SCOOP_TYPE_INSTANCE_INLINE_BYTES_V1) {
        scoop_startup_fatal("String binding is not a registered InlineBytes type");
    }
    scoop_thread_runtime_init();
    scoop_callback_runtime_init();
    scoop_rt_gc_init();
    scoop_profile_runtime_ready();
}

int32_t scoop_startup_claim_modules(bool *first) {
    uint32_t state = atomic_load_explicit(&app_state, memory_order_acquire);
    if (state == APP_FAILED) return SCOOP_APP_INIT_FAILED;
    if (state == APP_INITIALIZING ||
        !atomic_compare_exchange_strong(&app_state, &state, APP_INITIALIZING))
        return SCOOP_APP_INIT_IN_PROGRESS;
    *first = state == APP_UNINITIALIZED;
    return SCOOP_APP_INIT_OK;
}

void scoop_startup_finish_modules(bool first, bool published, bool success) {
    uint32_t state = first && !success ? (published ? APP_FAILED : APP_UNINITIALIZED) : APP_READY;
    atomic_store_explicit(&app_state, state, memory_order_release);
}

static StartupResult initialize(const ScoopImageDescriptorV1 *const *images,
                                uint64_t image_count, StartupEntry entry,
                                uint32_t enable_stack_trace) {
    scoop_startup_begin(entry.kind == STARTUP_NATIVE_APP, enable_stack_trace);
    STARTUP_BEGIN();
    const ScoopStartupImages *loaded = scoop_startup_open_images(images, image_count);
    STARTUP_MEASURE(STARTUP_LOADED_IMAGES);
    ScoopImageRegistry *registry =
        entry.kind == STARTUP_PROGRAM
            ? scoop_image_collect(&loaded->ranges, images, image_count, entry.root.program)
            : scoop_image_collect_native_app(&loaded->ranges, images, image_count,
                                             entry.root.native_app);
    registry->shared_runtime = loaded->shared_runtime;
    STARTUP_MEASURE(STARTUP_COLLECT_RECORDS);
    scoop_image_validate_code_and_types(registry);
    STARTUP_MEASURE(STARTUP_CODE_AND_TYPES);
    scoop_image_validate_storage_and_units(registry);
    STARTUP_MEASURE(STARTUP_STORAGE_AND_UNITS);
#ifndef SCOOP_EXPLICIT_FRAMES
    scoop_image_stackmaps(registry, scoop_platform_bundle()->managed_frames);
#endif
    STARTUP_MEASURE(STARTUP_STACKMAPS);
    scoop_image_publish(registry);
    scoop_startup_runtime(registry);
    ScoopThreadState *owned_attachment = NULL;
    if (entry.kind == STARTUP_PROGRAM)
        scoop_thread_attach_main();
    else
        owned_attachment = scoop_thread_attach_foreign();
    STARTUP_MEASURE(STARTUP_RUNTIME_INIT);
    for (size_t index = 0; index < registry->eager_unit_count; index++) {
        const ScoopInitializationUnitDescriptorV1 *unit = registry->eager_units[index];
        if (scoop_startup_call_gateway(unit->startup_gateway) != 0) {
            return (StartupResult){registry, unit, owned_attachment};
        }
    }
    STARTUP_MEASURE(STARTUP_EAGER_INIT);
    STARTUP_REPORT(registry);
    return (StartupResult){registry, NULL, owned_attachment};
}

int scoop_rt_run_program(const ScoopImageDescriptorV1 *const *images, uint64_t image_count,
                         const ScoopRootEntryDescriptorV1 *root_entry, int32_t argc,
                         const char *const *argv, uint32_t enable_stack_trace) {
    atomic_store_explicit(&app_state, APP_INITIALIZING, memory_order_release);
    program_argc = argc;
    program_argv = argv;
    StartupResult result =
        initialize(images, image_count,
                   (StartupEntry){.kind = STARTUP_PROGRAM, .root.program = root_entry},
                   enable_stack_trace);
    ScoopImageRegistry *registry = result.registry;
    if (result.failed_unit != NULL)
        scoop_startup_report_failure(result.failed_unit->failure_root, result.failed_unit);
    scoop_callback_publish_exports();
    atomic_store_explicit(&app_state, APP_READY, memory_order_release);
    int32_t exit_code = 0;
    if (scoop_startup_call_root(root_entry->gateway, argc, argv, &exit_code) != 0)
        scoop_startup_report_failure(root_entry->failure_root, NULL);
    uint32_t state = APP_READY;
    if (!atomic_compare_exchange_strong(&app_state, &state, APP_INITIALIZING))
        scoop_startup_fatal("module load in progress during shutdown");
    uint64_t attached = scoop_thread_prepare_shutdown();
    ScoopCallbackShutdownCounts callbacks = scoop_callback_prepare_shutdown();
    if (attached != 0 || callbacks.active != 0 || callbacks.owned_tokens != 0) {
        fprintf(stderr,
                "scoop: shutdown failed: non-main threads=%" PRIu64
                ", active callbacks=%" PRIu64 ", owned tokens=%" PRIu64 "\n",
                attached, callbacks.active, callbacks.owned_tokens);
        scoop_rt_exit(1);
    }
    scoop_eh_prepare_shutdown();
    scoop_gc_shutdown();
    scoop_thread_detach_main();
    scoop_thread_runtime_finish_shutdown();
    scoop_gc_report_metrics();
    scoop_profile_finish("return", exit_code);
    scoop_startup_close_images(registry);
    return exit_code;
}

static int32_t init_host(const ScoopImageDescriptorV1 *const *images,
                         uint64_t image_count,
                         const ScoopNativeAppEntryDescriptorV1 *root_entry,
                         const void *host_api, void *out_app_api,
                         ScoopAppError *out_error, uint32_t enable_stack_trace) {
    if (out_error != NULL)
        *out_error = (ScoopAppError){0};
    if (root_entry != NULL && (host_api == NULL || out_app_api == NULL))
        return SCOOP_APP_INIT_INVALID_ARGUMENT;
    uint32_t state = APP_UNINITIALIZED;
    if (!atomic_compare_exchange_strong_explicit(&app_state, &state, APP_INITIALIZING,
                                                 memory_order_acq_rel, memory_order_acquire)) {
        switch (state) {
        case APP_INITIALIZING:
            return SCOOP_APP_INIT_IN_PROGRESS;
        case APP_READY:
            return SCOOP_APP_INIT_ALREADY_INITIALIZED;
        case APP_FAILED:
            if (out_error != NULL)
                *out_error = app_error;
            return SCOOP_APP_INIT_FAILED;
        default:
            scoop_startup_fatal("invalid native-app initialization state");
        }
    }
    ScoopFloatEnvironment saved_environment;
    scoop_float_enter(&saved_environment);
    program_argc = 0;
    program_argv = NULL;
    StartupResult result =
        initialize(images, image_count,
                   (StartupEntry){.kind = STARTUP_NATIVE_APP, .root.native_app = root_entry},
                   enable_stack_trace);
    const ScoopStaticStorageDescriptorV1 *failure = NULL;
    if (result.failed_unit != NULL)
        failure = result.failed_unit->failure_root;
    else if (root_entry != NULL &&
             scoop_startup_call_native_app(root_entry->gateway, host_api, out_app_api) != 0)
        failure = root_entry->failure_root;
    if (failure != NULL)
        app_error = scoop_startup_copy_failure(failure, result.failed_unit);
    if (result.owned_attachment)
        scoop_thread_detach_foreign(result.owned_attachment);
    scoop_float_leave(&saved_environment);
    if (failure == NULL)
        scoop_callback_publish_exports();
    atomic_store_explicit(&app_state, failure == NULL ? APP_READY : APP_FAILED,
                          memory_order_release);
    if (failure != NULL) {
        if (out_error != NULL)
            *out_error = app_error;
        return SCOOP_APP_INIT_FAILED;
    }
    return SCOOP_APP_INIT_OK;
}

int32_t scoop_rt_init_library(const ScoopImageDescriptorV1 *const *images,
                              uint64_t image_count, uint32_t enable_stack_trace) {
    return init_host(images, image_count, NULL, NULL, NULL, NULL, enable_stack_trace);
}

int32_t scoop_rt_init_native_app(const ScoopImageDescriptorV1 *const *images,
                         uint64_t image_count,
                         const ScoopNativeAppEntryDescriptorV1 *root_entry,
                         const void *host_api, void *out_app_api,
                         ScoopAppError *out_error, uint32_t enable_stack_trace) {
    if (root_entry == NULL)
        return SCOOP_APP_INIT_INVALID_ARGUMENT;
    return init_host(images, image_count, root_entry, host_api, out_app_api, out_error,
                     enable_stack_trace);
}
