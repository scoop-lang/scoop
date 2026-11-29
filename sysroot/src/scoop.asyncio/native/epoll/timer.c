#include "../common/deadline.h"
#include "backend.h"
#include <errno.h>
#include <stddef.h>
#include <sys/timerfd.h>
#include <unistd.h>

typedef struct {
    ScoopIoRequest request;
    ScoopIoWatch watch;
    ScoopIoDeadline deadline;
} Timer;

static void finish(ScoopIoRequest *native) {
    Timer *timer = (void *)native;
    int status = scoop_io_watch_close(&timer->watch);
    if (native->completion.event.kind == SCOOP_IO_POSIX_ERROR)
        status = 0;
    scoop_io_complete(native->loop, &native->completion, status);
}

static void arm(Timer *timer) {
    int64_t remaining = scoop_io_remaining(timer->deadline);
    if (!remaining) {
        scoop_io_request_end(&timer->request);
        return;
    }
    struct itimerspec spec = {
        .it_value = {.tv_sec = remaining / 1000000000, .tv_nsec = remaining % 1000000000}};
    if (timerfd_settime(timer->watch.fd, 0, &spec, NULL) < 0)
        scoop_io_request_error(&timer->request, errno);
}

static void ready(ScoopIoWatch *watch, uint32_t events) {
    Timer *timer = (void *)((char *)watch - offsetof(Timer, watch));
    if (events & (EPOLLERR | EPOLLHUP)) {
        scoop_io_request_error(&timer->request, EIO);
        return;
    }
    uint64_t expirations;
    ssize_t count;
    do {
        count = read(watch->fd, &expirations, sizeof(expirations));
    } while (count < 0 && errno == EINTR);
    if (count < 0 && errno == EAGAIN)
        return;
    if (count != sizeof(expirations)) {
        scoop_io_request_error(&timer->request, count < 0 ? errno : EIO);
        return;
    }
    // Recheck the full deadline after a representable interval has expired.
    arm(timer);
}

ScoopIoStatus scoop_io_timer_start(ScoopIoLoop *loop, int64_t id, int64_t seconds, int nanos) {
    Timer *timer = calloc(1, sizeof(*timer));
    if (!timer)
        return scoop_io_errno(-ENOMEM);
    timer->deadline = scoop_io_deadline(seconds, nanos);
    timer->request.finish = finish;
    timer->watch = (ScoopIoWatch){.loop = loop, .fd = -1, .ready = ready};
    scoop_io_request_init(&timer->request, loop, id);
    if (!scoop_io_remaining(timer->deadline)) {
        scoop_io_request_end(&timer->request);
        return scoop_io_errno(0);
    }
    timer->watch.fd = timerfd_create(CLOCK_MONOTONIC, TFD_CLOEXEC | TFD_NONBLOCK);
    if (timer->watch.fd < 0)
        scoop_io_request_error(&timer->request, errno);
    else {
        int status = scoop_io_watch_update(&timer->watch, EPOLLIN);
        if (status < 0)
            scoop_io_request_error(&timer->request, -status);
        else
            arm(timer);
    }
    return scoop_io_errno(0);
}

void scoop_io_timer_cancel(ScoopIoLoop *loop, int64_t id) { scoop_io_request_cancel(loop, id); }
