#include "loop_test.h"
#include <limits.h>
#include <time.h>

static int64_t now(void) {
    struct timespec time;
    clock_gettime(CLOCK_MONOTONIC, &time);
    return (int64_t)time.tv_sec * 1000000000 + time.tv_nsec;
}

int scoop_test_epoll_timers(void) {
    ScoopIoCreated created = scoop_io_loop_create();
    ScoopIoLoop *loop = created.pointer;
    CHECK(loop && !created.status.code);
    int64_t start = now();
    CHECK(!scoop_io_timer_start(loop, 1, 0, 10000000).code);
    CHECK(scoop_io_loop_destroy(loop).code == EBUSY);
    ScoopIoEvent event;
    CHECK(!receive_events(loop, &event, 1));
    CHECK(event.id == 1 && event.kind == SCOOP_IO_DONE && now() - start >= 10000000);
    CHECK(!scoop_io_timer_start(loop, 2, INT64_MAX, 999999999).code);
    scoop_io_timer_cancel(loop, 2);
    CHECK(!receive_events(loop, &event, 1));
    CHECK(event.id == 2 && event.kind == SCOOP_IO_POSIX_ERROR && event.code == ECANCELED);
    enum { COUNT = SCOOP_IO_BATCH_CAPACITY * 2 + 3 };
    ScoopIoEvent events[COUNT];
    for (int i = 0; i < COUNT; i++)
        CHECK(!scoop_io_timer_start(loop, i + 10, 0, 0).code);
    CHECK(!receive_events(loop, events, COUNT));
    for (int i = 0; i < COUNT; i++)
        CHECK(events[i].id == i + 10 && events[i].kind == SCOOP_IO_DONE);
    return finish_loop(loop);
}

typedef struct {
    ScoopIoLoop *loop;
    pthread_mutex_t mutex;
    pthread_cond_t changed;
    int consumed;
} Wake;

static void *wake_thread(void *data) {
    Wake *wake = data;
    for (int i = 0; i < 128; i++) {
        scoop_io_loop_wake(wake->loop);
        pthread_mutex_lock(&wake->mutex);
        while (wake->consumed <= i)
            pthread_cond_wait(&wake->changed, &wake->mutex);
        pthread_mutex_unlock(&wake->mutex);
    }
    return NULL;
}

int scoop_test_epoll_notifications(void) {
    ScoopIoLoop *loop = scoop_io_loop_create().pointer;
    CHECK(loop);
    for (int i = 0; i < 100; i++)
        scoop_io_loop_wake(loop);
    struct pollfd descriptor = {.fd = scoop_io_loop_descriptor(loop), .events = POLLIN};
    CHECK(poll(&descriptor, 1, 0) == 1);
    CHECK(!scoop_io_loop_poll(loop, false).code);
    CHECK(poll(&descriptor, 1, 0) == 0);
    // Publication before or after owner consumption must remain observable to the host.
    Wake wake = {.loop = loop};
    CHECK(!pthread_mutex_init(&wake.mutex, NULL));
    CHECK(!pthread_cond_init(&wake.changed, NULL));
    pthread_t worker;
    CHECK(!pthread_create(&worker, NULL, wake_thread, &wake));
    for (int i = 0; i < 128; i++) {
        CHECK(poll(&descriptor, 1, 5000) == 1);
        CHECK(!scoop_io_loop_poll(loop, false).code);
        pthread_mutex_lock(&wake.mutex);
        wake.consumed++;
        pthread_cond_signal(&wake.changed);
        pthread_mutex_unlock(&wake.mutex);
    }
    CHECK(!pthread_join(worker, NULL));
    pthread_cond_destroy(&wake.changed);
    pthread_mutex_destroy(&wake.mutex);
    return finish_loop(loop);
}

#ifdef SCOOP_EPOLL_TEST_MAIN
int main(void) {
    const struct {
        const char *name;
        int (*run)(void);
    } tests[] = {{"timers and completion batches", scoop_test_epoll_timers},
                 {"persistent notifications", scoop_test_epoll_notifications},
                 {"TCP readiness and cancellation", scoop_test_epoll_tcp},
                 {"TCP backpressure and duplex close", scoop_test_epoll_backpressure},
                 {"UDP packet boundaries", scoop_test_epoll_udp},
                 {"worker retirement", scoop_test_epoll_workers}};
    for (unsigned i = 0; i < sizeof(tests) / sizeof(tests[0]); i++) {
        int status = tests[i].run();
        printf("%s: %s (%d)\n", tests[i].name, status ? "FAILED" : "passed", status);
        fflush(stdout);
        if (status)
            return 1;
    }
    return 0;
}
#endif
