#pragma once

#include <stdint.h>

typedef struct {
    void (*event)(int32_t phase);
    const char *system_url;
} NetworkHost;

typedef struct {
    int32_t (*scene)(void *context, void *scene, int32_t operation);
    void *context;
} NetworkProbe;
