#include "scoop_rt.h"
#include "profiling.h"
#include "platform/primitives.h"

#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>

/* Training counters retain native IDs only and never keep a managed object alive. */
typedef struct ReceiverCount {
    uint64_t site, type, count;
    struct ReceiverCount *next;
} ReceiverCount;

static ReceiverCount *buckets[256];
static ScoopPlatformMutex profile_lock = SCOOP_PLATFORM_MUTEX_INIT;
static ScoopPlatformOnce profile_once = SCOOP_PLATFORM_ONCE_INIT;
static bool enabled;

void scoop_receiver_write(FILE *file) {
    scoop_runtime_platform_mutex_lock(&profile_lock);
    fputs("[optimization]\nreceivers = [\n", file);
    for (size_t i = 0; i < sizeof(buckets) / sizeof(*buckets); ++i) {
        for (ReceiverCount *entry = buckets[i]; entry != NULL; entry = entry->next) {
            fprintf(file, "  \"%016" PRIx64 " %016" PRIx64 " %" PRIu64 "\",\n",
                    entry->site, entry->type, entry->count);
        }
    }
    fputs("]\n", file);
    scoop_runtime_platform_mutex_unlock(&profile_lock);
}

static void write_profile(void) {
    const char *path = getenv("SCOOP_RECEIVER_PROFILE");
    if (path == NULL || *path == '\0') return;
    FILE *file = fopen(path, "w");
    if (file == NULL) {
        perror("SCOOP_RECEIVER_PROFILE");
        return;
    }
    scoop_receiver_write(file);
    if (fclose(file) != 0) perror("SCOOP_RECEIVER_PROFILE");
}

static void enable_profile(void) {
    const char *path = getenv("SCOOP_RECEIVER_PROFILE");
    enabled = scoop_profile_receiver_file() != NULL ||
              (path != NULL && *path != '\0' && atexit(write_profile) == 0);
}

void scoop_rt_record_receiver(uint64_t site, const ScoopTypeDescriptor *td) {
    scoop_runtime_platform_once(&profile_once, enable_profile);
    if (!enabled) return;
    const uint64_t type = td->type_id;
    ReceiverCount **bucket = &buckets[(site ^ type) & 255];
    scoop_runtime_platform_mutex_lock(&profile_lock);
    ReceiverCount *entry = *bucket;
    while (entry != NULL && (entry->site != site || entry->type != type)) entry = entry->next;
    if (entry == NULL) {
        entry = malloc(sizeof(*entry));
        if (entry == NULL) abort();
        *entry = (ReceiverCount){site, type, 0, *bucket};
        *bucket = entry;
    }
    if (entry->count != UINT64_MAX) ++entry->count;
    scoop_runtime_platform_mutex_unlock(&profile_lock);
}
