#ifndef SCOOP_ASYNCIO_EPOLL_BACKEND_H
#define SCOOP_ASYNCIO_EPOLL_BACKEND_H

#include "../common/work.h"
#include <pthread.h>
#include <sys/epoll.h>

typedef struct ScoopIoWatch {
    ScoopIoLoop *loop;
    int fd;
    uint32_t events;
    void (*ready)(struct ScoopIoWatch *, uint32_t);
} ScoopIoWatch;

typedef struct ScoopIoRequest {
    ScoopIoCompletion completion;
    ScoopIoLoop *loop;
    struct ScoopIoRequest *next;
    void (*ready)(struct ScoopIoRequest *, uint32_t);
    void (*finish)(struct ScoopIoRequest *);
} ScoopIoRequest;

struct ScoopIoLoop {
    int poller, notification, failure;
    pthread_mutex_t mutex;
    bool notified, failure_reported;
    unsigned work_runners;
    int64_t completions;
    ScoopIoEvent batch[SCOOP_IO_BATCH_CAPACITY];
    ScoopIoTcpSubmissions tcp_submissions;
    ScoopIoCompletion *retired_batch;
    ScoopIoCompletion *head, *tail;
    ScoopIoRequest *requests;
    ScoopIoWork *work, *pending_head, *pending_tail, *finished_head, *finished_tail;
};

void scoop_io_notify_locked(ScoopIoLoop *loop);
void scoop_io_fail(ScoopIoLoop *loop, int error);
int scoop_io_watch_update(ScoopIoWatch *watch, uint32_t events);
int scoop_io_watch_close(ScoopIoWatch *watch);
void scoop_io_request_init(ScoopIoRequest *request, ScoopIoLoop *loop, int64_t id);
void scoop_io_request_end(ScoopIoRequest *request);
void scoop_io_request_error(ScoopIoRequest *request, int error);
void scoop_io_request_cancel(ScoopIoLoop *loop, int64_t id);

#endif
