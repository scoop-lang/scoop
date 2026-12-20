// The Wasmtime process captures output. WASI P1 cannot redirect individual file descriptors.
#define _POSIX_C_SOURCE 200809L
#include "../../native/test_io.h"
#include <time.h>

static int64_t started;

static int64_t now(void) {
    struct timespec t;
    if (clock_gettime(CLOCK_MONOTONIC, &t))
        return -1;
    return (int64_t)t.tv_sec * INT64_C(1000000000) + t.tv_nsec;
}

int scoop_test_capture_begin(uint64_t sequence) {
    (void)sequence;
    started = now();
    return started < 0 ? -1 : 0;
}

int64_t scoop_test_capture_end(void) {
    int64_t end = now();
    return end < started ? -1 : end - started;
}
