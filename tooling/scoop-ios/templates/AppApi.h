#pragma once
#include <stdint.h>

enum { AppTerminate = 3 };

typedef struct {
    int32_t (*handle)(void *context, void *sender, int32_t event, void *payload);
    void *context;
} SceneApi;
