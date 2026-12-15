#ifndef _WIN32
#define _GNU_SOURCE 1
#endif
#include "thread_attributes.h"
#include <errno.h>
#include <limits.h>
#include <stdlib.h>
#include <string.h>
#ifdef __APPLE__
#include <pthread/qos.h>
#elif !defined(_WIN32)
#include <sched.h>
#include <sys/resource.h>
#endif

#ifndef _WIN32
static int prepare_posix(struct ScoopThreadAttributes *settings, int64_t size, int32_t priority) {
    int error = pthread_attr_init(&settings->posix);
    if (error != 0)
        return error;
    if (size)
        error = pthread_attr_setstacksize(&settings->posix, (size_t)size);
#ifdef __APPLE__
    if (!error && priority) {
        static const qos_class_t levels[] = {QOS_CLASS_UNSPECIFIED,    QOS_CLASS_BACKGROUND,
                                             QOS_CLASS_UTILITY,        QOS_CLASS_DEFAULT,
                                             QOS_CLASS_USER_INITIATED, QOS_CLASS_USER_INTERACTIVE};
        error = pthread_attr_set_qos_class_np(&settings->posix, levels[priority], 0);
    }
#else
    (void)priority;
#endif
    if (!error)
        error = pthread_mutex_init(&settings->lock, NULL);
    if (!error) {
        error = pthread_cond_init(&settings->changed, NULL);
        if (error)
            pthread_mutex_destroy(&settings->lock);
    }
    if (error)
        pthread_attr_destroy(&settings->posix);
    return error;
}

pthread_attr_t *scoop_platform_pthread_attributes(struct ScoopThreadAttributes *settings) {
    return &settings->posix;
}
#endif

struct ScoopThreadAttributes *scoop_platform_thread_settings(int64_t size, int32_t priority) {
    struct ScoopThreadAttributes *settings = calloc(1, sizeof(*settings));
    if (!settings)
        return NULL;
#ifdef _WIN32
    (void)priority;
    int error = size > UINT_MAX ? EINVAL : 0;
    settings->reserve = (unsigned)size;
    InitializeSRWLock(&settings->lock);
    InitializeConditionVariable(&settings->changed);
#else
    int error = prepare_posix(settings, size, priority);
#endif
    if (error) {
        free(settings);
        errno = error;
        return NULL;
    }
    return settings;
}

void scoop_platform_thread_settings_destroy(struct ScoopThreadAttributes *settings) {
#ifndef _WIN32
    pthread_cond_destroy(&settings->changed);
    pthread_mutex_destroy(&settings->lock);
    pthread_attr_destroy(&settings->posix);
#endif
    free(settings);
}

/* A single publisher and waiter. The worker never accesses settings after unlocking. */
void scoop_platform_thread_initialized(struct ScoopThreadAttributes *settings, int32_t result) {
#ifdef _WIN32
    AcquireSRWLockExclusive(&settings->lock);
    settings->startup = result;
    WakeConditionVariable(&settings->changed);
    ReleaseSRWLockExclusive(&settings->lock);
#else
    pthread_mutex_lock(&settings->lock);
    settings->startup = result;
    pthread_cond_signal(&settings->changed);
    pthread_mutex_unlock(&settings->lock);
#endif
}

int32_t scoop_platform_thread_wait_initialized(struct ScoopThreadAttributes *settings) {
#ifdef _WIN32
    AcquireSRWLockExclusive(&settings->lock);
    while (!settings->startup)
        SleepConditionVariableSRW(&settings->changed, &settings->lock, INFINITE, 0);
    int result = settings->startup;
    ReleaseSRWLockExclusive(&settings->lock);
#else
    pthread_mutex_lock(&settings->lock);
    while (!settings->startup)
        pthread_cond_wait(&settings->changed, &settings->lock);
    int result = settings->startup;
    pthread_mutex_unlock(&settings->lock);
#endif
    return result;
}

int32_t scoop_platform_thread_name(const uint8_t *bytes, int64_t length) {
#ifdef _WIN32
    if (length > INT_MAX)
        return ERROR_INVALID_NAME;
    int count = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)bytes, (int)length,
                                    NULL, 0);
    if (!count)
        return (int32_t)GetLastError();
    WCHAR *name = calloc((size_t)count + 1, sizeof(WCHAR));
    if (!name)
        return ERROR_NOT_ENOUGH_MEMORY;
    if (!MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, (const char *)bytes, (int)length, name,
                             count)) {
        int error = (int)GetLastError();
        free(name);
        return error;
    }
    HRESULT hr = SetThreadDescription(GetCurrentThread(), name);
    free(name);
    return SUCCEEDED(hr) ? 0 : (int32_t)HRESULT_CODE(hr);
#else
#ifdef __APPLE__
    char name[64];
#else
    char name[16];
#endif
    if ((uint64_t)length >= sizeof(name))
        return ERANGE;
    memcpy(name, bytes, (size_t)length);
    name[length] = '\0';
#ifdef __APPLE__
    return pthread_setname_np(name);
#else
    return pthread_setname_np(pthread_self(), name);
#endif
#endif
}

int32_t scoop_platform_thread_priority(int32_t priority) {
#ifdef _WIN32
    static const int levels[] = {0,
                                 THREAD_PRIORITY_LOWEST,
                                 THREAD_PRIORITY_BELOW_NORMAL,
                                 THREAD_PRIORITY_NORMAL,
                                 THREAD_PRIORITY_ABOVE_NORMAL,
                                 THREAD_PRIORITY_HIGHEST};
    return SetThreadPriority(GetCurrentThread(), levels[priority]) ? 0 : (int32_t)GetLastError();
#elif defined(__APPLE__)
    /* Applied to pthread_attr_t before the user's native configurator. */
    (void)priority;
    return 0;
#else
    static const int levels[] = {0, 15, 5, 0, -5, -10};
    return setpriority(PRIO_PROCESS, 0, levels[priority]) == 0 ? 0 : errno;
#endif
}

int32_t scoop_platform_thread_affinity(const int32_t *cpus, int64_t count) {
#ifdef _WIN32
    int32_t group = cpus[0] / 64;
    if (group >= GetActiveProcessorGroupCount() || cpus[count - 1] / 64 != group)
        return ERROR_INVALID_PARAMETER;
    GROUP_AFFINITY requested = {0};
    requested.Group = (WORD)group;
    for (int64_t i = 0; i < count; ++i)
        requested.Mask |= (KAFFINITY)1 << (cpus[i] % 64);
    return SetThreadGroupAffinity(GetCurrentThread(), &requested, NULL) ? 0
                                                                        : (int32_t)GetLastError();
#elif defined(__APPLE__)
    (void)cpus;
    (void)count;
    return ENOTSUP;
#else
    /* Query kernel mask width rather than assuming CPU_SETSIZE or a dense CPU range. */
    size_t size = sizeof(cpu_set_t);
    cpu_set_t *mask;
    for (;;) {
        mask = malloc(size);
        if (!mask)
            return ENOMEM;
        if (sched_getaffinity(0, size, mask) == 0)
            break;
        int error = errno;
        free(mask);
        if (error != EINVAL || size > SIZE_MAX / 2)
            return error;
        size *= 2;
    }
    if ((size_t)cpus[count - 1] / CHAR_BIT >= size) {
        free(mask);
        return EINVAL;
    }
    CPU_ZERO_S(size, mask);
    for (int64_t i = 0; i < count; ++i)
        CPU_SET_S(cpus[i], size, mask);
    int error = 0;
    if (sched_setaffinity(0, size, mask) != 0 || sched_getaffinity(0, size, mask) != 0)
        error = errno;
    else
        for (int64_t i = 0; i < count; ++i)
            if (!CPU_ISSET_S(cpus[i], size, mask)) {
                error = EINVAL;
                break;
            }
    free(mask);
    return error;
#endif
}
