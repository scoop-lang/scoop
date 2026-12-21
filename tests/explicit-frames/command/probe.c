#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#ifdef __linux__
#include <pthread.h>
#include <stdatomic.h>
#include <time.h>
#ifndef __GLIBC__
_Static_assert(sizeof(time_t) == 8, "musl time64 required");
#endif
#endif

int32_t probe_read(void) {
    fputs("ready\n", stdout);
    fflush(stdout);
    return getchar();
}

typedef struct {
    double x, y;
} Pair;
typedef int32_t (*Callback)(int32_t, void *);

#ifdef __linux__
typedef struct {
    Callback call;
    void *context;
    int32_t input;
    int32_t result;
} Task;

static _Atomic uint64_t completed;

static void *worker(void *arg) {
    Task *task = arg;
    for (int i = 0; i < 4; i++)
        task->result = task->call(task->input, task->context);
    atomic_fetch_add(&completed, 1);
    return NULL;
}
#endif

Pair probe_pair(Pair value, double scale, Callback call, void *context) {
    int32_t x = (int32_t)(value.x * scale), y = (int32_t)(value.y * scale);
#ifdef __linux__
    Task tasks[] = {{call, context, x, 0}, {call, context, y, 0}};
    pthread_t threads[2];
    for (int i = 0; i < 2; i++)
        if (pthread_create(&threads[i], NULL, worker, &tasks[i]))
            abort();
    for (int i = 0; i < 2; i++)
        if (pthread_join(threads[i], NULL))
            abort();
    if (atomic_load(&completed) != 2)
        return (Pair){0};
    return (Pair){tasks[0].result, tasks[1].result};
#else
    return (Pair){call(x, context), call(y, context)};
#endif
}
