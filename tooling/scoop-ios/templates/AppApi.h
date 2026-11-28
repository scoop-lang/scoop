#pragma once
#include <stdint.h>

typedef struct {
    int32_t (*increment)(void *context);
    void *context;
} CounterApi;
