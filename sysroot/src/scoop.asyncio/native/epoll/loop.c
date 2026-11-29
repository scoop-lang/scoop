#include "backend.h"
#include <errno.h>
#include <sys/eventfd.h>
#include <unistd.h>

ScoopIoCreated scoop_io_loop_create(void) {
    ScoopIoLoop *loop = calloc(1, sizeof(*loop));
    if (!loop)
        return (ScoopIoCreated){NULL, scoop_io_errno(-ENOMEM)};
    int status = pthread_mutex_init(&loop->mutex, NULL);
    if (status) {
        free(loop);
        return (ScoopIoCreated){NULL, scoop_io_errno(-status)};
    }
    loop->poller = epoll_create1(EPOLL_CLOEXEC);
    if (loop->poller < 0) {
        status = errno;
        goto fail;
    }
    loop->notification = eventfd(0, EFD_CLOEXEC | EFD_NONBLOCK);
    if (loop->notification < 0) {
        status = errno;
        close(loop->poller);
        goto fail;
    }
    struct epoll_event event = {.events = EPOLLIN, .data.ptr = NULL};
    if (epoll_ctl(loop->poller, EPOLL_CTL_ADD, loop->notification, &event) < 0) {
        status = errno;
        close(loop->notification);
        close(loop->poller);
        goto fail;
    }
    return (ScoopIoCreated){loop, scoop_io_errno(0)};
fail:
    pthread_mutex_destroy(&loop->mutex);
    free(loop);
    return (ScoopIoCreated){NULL, scoop_io_errno(-status)};
}

void scoop_io_notify_locked(ScoopIoLoop *loop) {
    if (loop->notified)
        return;
    uint64_t hint = 1;
    ssize_t count;
    do {
        count = write(loop->notification, &hint, sizeof(hint));
    } while (count < 0 && errno == EINTR);
    if (count == sizeof(hint) || (count < 0 && errno == EAGAIN))
        loop->notified = true;
    else if (!loop->failure)
        loop->failure = count < 0 ? errno : EIO;
}

void scoop_io_loop_wake(ScoopIoLoop *loop) {
    pthread_mutex_lock(&loop->mutex);
    scoop_io_notify_locked(loop);
    pthread_mutex_unlock(&loop->mutex);
}

void scoop_io_fail(ScoopIoLoop *loop, int error) {
    pthread_mutex_lock(&loop->mutex);
    if (!loop->failure) {
        loop->failure = error;
        scoop_io_notify_locked(loop);
    }
    pthread_mutex_unlock(&loop->mutex);
}

static void consume_notification(ScoopIoLoop *loop) {
    pthread_mutex_lock(&loop->mutex);
    if (loop->notified) {
        uint64_t hints;
        ssize_t count;
        do {
            count = read(loop->notification, &hints, sizeof(hints));
        } while (count < 0 && errno == EINTR);
        if (count < 0 && errno != EAGAIN && !loop->failure)
            loop->failure = errno;
        loop->notified = false;
    }
    pthread_mutex_unlock(&loop->mutex);
}

int scoop_io_loop_descriptor(ScoopIoLoop *loop) {
    // The epoll descriptor also becomes readable for socket and timer readiness.
    return loop->poller;
}

ScoopIoStatus scoop_io_loop_poll(ScoopIoLoop *loop, bool wait) {
    pthread_mutex_lock(&loop->mutex);
    bool queued = loop->head || loop->pending_head || loop->finished_head ||
                  (loop->failure && !loop->failure_reported);
    pthread_mutex_unlock(&loop->mutex);
    struct epoll_event events[SCOOP_IO_BATCH_CAPACITY];
    int count;
    do {
        count = epoll_wait(loop->poller, events, SCOOP_IO_BATCH_CAPACITY, wait && !queued ? -1 : 0);
    } while (count < 0 && errno == EINTR);
    if (count < 0)
        scoop_io_fail(loop, errno);
    for (int i = 0; i < count; i++) {
        ScoopIoWatch *watch = events[i].data.ptr;
        if (watch)
            watch->ready(watch, events[i].events);
        else
            consume_notification(loop);
    }
    scoop_io_work_poll(loop);
    pthread_mutex_lock(&loop->mutex);
    int status = loop->failure_reported ? 0 : -loop->failure;
    loop->failure_reported = loop->failure != 0;
    pthread_mutex_unlock(&loop->mutex);
    return scoop_io_errno(status);
}

void scoop_io_complete(ScoopIoLoop *loop, ScoopIoCompletion *completion, int status) {
    if (status < 0) {
        completion->event.kind = SCOOP_IO_POSIX_ERROR;
        completion->event.code = -status;
    }
    completion->next = NULL;
    if (loop->tail)
        loop->tail->next = completion;
    else
        loop->head = completion;
    loop->tail = completion;
    loop->completions++;
}

bool scoop_io_loop_idle(ScoopIoLoop *loop) {
    if (loop->retired_batch || loop->tcp_submissions.count || loop->requests || loop->head)
        return false;
    pthread_mutex_lock(&loop->mutex);
    bool idle = !loop->work && !loop->work_runners;
    pthread_mutex_unlock(&loop->mutex);
    return idle;
}

ScoopIoStatus scoop_io_loop_destroy(ScoopIoLoop *loop) {
    if (!scoop_io_loop_idle(loop))
        return scoop_io_errno(-EBUSY);
    int status = close(loop->poller) < 0 ? -errno : 0;
    if (close(loop->notification) < 0 && !status)
        status = -errno;
    pthread_mutex_destroy(&loop->mutex);
    free(loop);
    return scoop_io_errno(status);
}
