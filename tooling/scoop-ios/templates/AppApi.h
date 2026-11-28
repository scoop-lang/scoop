#pragma once
#include <stdint.h>

enum { SceneConnect = 1, SceneDisconnect = 2, AppTerminate = 3 };

typedef struct {
    int32_t (*handle)(void *context, void *scene, int32_t event);
    void *context;
} SceneApi;
