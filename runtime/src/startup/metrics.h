#ifndef SCOOP_STARTUP_METRICS_H
#define SCOOP_STARTUP_METRICS_H

#include <inttypes.h>
#include <stdio.h>
#include "../profiling.h"
#include "internal.h"

#if (defined(SCOOP_ENABLE_STARTUP_STATS) && SCOOP_ENABLE_STARTUP_STATS) || \
    (defined(SCOOP_ENABLE_PROFILING) && SCOOP_ENABLE_PROFILING)
typedef enum StartupPhase {
    STARTUP_LOADED_IMAGES,
    STARTUP_COLLECT_RECORDS,
    STARTUP_CODE_AND_TYPES,
    STARTUP_STORAGE_AND_UNITS,
    STARTUP_STACKMAPS,
    STARTUP_RUNTIME_INIT,
    STARTUP_EAGER_INIT,
    STARTUP_PHASE_COUNT
} StartupPhase;

typedef struct StartupMetrics {
    uint64_t start;
    uint64_t previous;
    uint64_t phases[STARTUP_PHASE_COUNT];
} StartupMetrics;

static uint64_t startup_time_ns(void) {
    uint64_t value;
    if (!scoop_runtime_platform_monotonic_ns(&value)) {
        scoop_startup_fatal("cannot measure startup time");
    }
    return value;
}

static StartupMetrics startup_metrics_begin(void) {
    StartupMetrics metrics = {0};
    metrics.start = metrics.previous = startup_time_ns();
    return metrics;
}

static void startup_measure(StartupMetrics *metrics, StartupPhase phase) {
    uint64_t now = startup_time_ns();
    metrics->phases[phase] = now - metrics->previous;
    metrics->previous = now;
}

static void startup_write(FILE *output, const StartupMetrics *metrics, const ScoopImageRegistry *registry) {
    fprintf(output,
            "{\"scoop_startup\":1,\"total_ns\":%" PRIu64 ",\"phases_ns\":{"
            "\"loaded_images\":%" PRIu64 ",\"collect_records\":%" PRIu64
            ",\"code_and_types\":%" PRIu64 ",\"storage_and_units\":%" PRIu64
            ",\"stackmaps\":%" PRIu64 ",\"runtime_init\":%" PRIu64 ",\"eager_init\":%" PRIu64
            "},\"counts\":{"
            "\"images\":%zu,\"loaded_images\":%zu,\"types\":%zu,\"callables\":%zu,"
            "\"safepoints\":%zu,\"stackmap_records\":%zu,\"scan_programs\":%zu,"
            "\"static_storages\":%zu,\"static_roots\":%zu,\"immortals\":%zu,"
            "\"initialization_units\":%zu,\"eager_units\":%zu,\"context_keys\":"
            "%" PRIu64 "}}\n",
            metrics->previous - metrics->start, metrics->phases[STARTUP_LOADED_IMAGES],
            metrics->phases[STARTUP_COLLECT_RECORDS], metrics->phases[STARTUP_CODE_AND_TYPES],
            metrics->phases[STARTUP_STORAGE_AND_UNITS], metrics->phases[STARTUP_STACKMAPS],
            metrics->phases[STARTUP_RUNTIME_INIT], metrics->phases[STARTUP_EAGER_INIT],
            registry->image_count, registry->loaded->code_range_count,
            registry->tables[SCOOP_RECORD_TYPE].count,
            registry->tables[SCOOP_RECORD_CALLABLE].count, registry->stackmaps.record_count,
            registry->stackmaps.record_count, scoop_image_scan_program_count(registry),
            registry->tables[SCOOP_RECORD_STORAGE].count, registry->static_root_count,
            registry->tables[SCOOP_RECORD_IMMORTAL].count,
            registry->tables[SCOOP_RECORD_UNIT].count, registry->eager_unit_count,
            registry->context_key_count);
}

static void startup_report(const StartupMetrics *metrics, const ScoopImageRegistry *registry) {
#if defined(SCOOP_ENABLE_STARTUP_STATS) && SCOOP_ENABLE_STARTUP_STATS
    startup_write(stderr, metrics, registry);
#endif
    FILE *output = scoop_profile_metrics_file();
    if (output != NULL) startup_write(output, metrics, registry);
}

#define STARTUP_BEGIN() StartupMetrics metrics = startup_metrics_begin()
#define STARTUP_MEASURE(phase) startup_measure(&metrics, phase)
#define STARTUP_REPORT(registry) startup_report(&metrics, registry)
#else
#define STARTUP_BEGIN() ((void)0)
#define STARTUP_MEASURE(phase) ((void)0)
#define STARTUP_REPORT(registry) ((void)0)
#endif

#endif
