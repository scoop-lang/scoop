#include "backend.h"
#include <errno.h>
#include <unistd.h>

int scoop_io_watch_update(ScoopIoWatch *watch, uint32_t events) {
    if (watch->events == events)
        return 0;
    int operation = !events ? EPOLL_CTL_DEL : watch->events ? EPOLL_CTL_MOD : EPOLL_CTL_ADD;
    struct epoll_event event = {.events = events, .data.ptr = watch};
    int status;
    do {
        status = epoll_ctl(watch->loop->poller, operation, watch->fd, &event);
    } while (status < 0 && errno == EINTR);
    if (status < 0)
        return -errno;
    watch->events = events;
    return 0;
}

int scoop_io_watch_close(ScoopIoWatch *watch) {
    int status = scoop_io_watch_update(watch, 0);
    if (watch->fd >= 0) {
        if (close(watch->fd) < 0 && !status)
            status = -errno;
        watch->fd = -1;
    }
    return status;
}

void scoop_io_request_init(ScoopIoRequest *request, ScoopIoLoop *loop, int64_t id) {
    request->loop = loop;
    request->completion.event.id = id;
    request->next = loop->requests;
    loop->requests = request;
}

void scoop_io_request_end(ScoopIoRequest *request) {
    ScoopIoRequest **entry = &request->loop->requests;
    while (*entry != request)
        entry = &(*entry)->next;
    *entry = request->next;
    request->finish(request);
}

void scoop_io_request_error(ScoopIoRequest *request, int error) {
    request->completion.event.kind = SCOOP_IO_POSIX_ERROR;
    request->completion.event.code = error;
    scoop_io_request_end(request);
}

void scoop_io_request_cancel(ScoopIoLoop *loop, int64_t id) {
    for (ScoopIoRequest *request = loop->requests; request; request = request->next) {
        if (request->completion.event.id == id) {
            scoop_io_request_error(request, ECANCELED);
            return;
        }
    }
}
