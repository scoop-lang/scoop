#ifndef SCOOP_PLATFORM_THREAD_ATTRIBUTES_H
#define SCOOP_PLATFORM_THREAD_ATTRIBUTES_H

#include <stdint.h>
#ifdef _WIN32
#include "windows_api.h"
#else
#include <pthread.h>
#endif

/* Owned by the creator until thread initialization has published its result. */
struct ScoopThreadAttributes {
#ifdef _WIN32
    unsigned reserve;
    SRWLOCK lock;
    CONDITION_VARIABLE changed;
#else
    pthread_attr_t posix;
    pthread_mutex_t lock;
    pthread_cond_t changed;
#endif
    int startup;
};

#endif
