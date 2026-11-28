#pragma once
#include <stdint.h>

typedef struct {
    int32_t initial_value;
} HostApi;

typedef struct {
    int32_t (*count)(int32_t delta, void *context);
    void *context;
} AppApi;
