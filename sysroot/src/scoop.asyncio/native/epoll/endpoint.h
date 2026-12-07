#ifndef SCOOP_ASYNCIO_EPOLL_ENDPOINT_H
#define SCOOP_ASYNCIO_EPOLL_ENDPOINT_H

#include "../common/socket.h"
#include "backend.h"

typedef struct ScoopIoEndpoint {
    ScoopIoCompletion completion;
    ScoopIoLoop *loop;
    ScoopIoWatch watch;
    int read_error;
    unsigned active;
    bool closing, eof;
    ScoopIoRequest *input, *output;
} ScoopIoEndpoint;

int scoop_io_nonblocking(int fd);
int scoop_io_endpoint_update(ScoopIoEndpoint *endpoint);
void scoop_io_endpoint_idle(ScoopIoEndpoint *endpoint);
void scoop_io_endpoint_finished(ScoopIoRequest *request, ScoopIoEndpoint *endpoint, bool writing);
void scoop_io_endpoint_cancel(ScoopIoEndpoint *endpoint, int64_t id);
int scoop_io_endpoint_close(ScoopIoEndpoint *endpoint, int64_t id);
ScoopIoEndpoint *scoop_io_endpoint_new(ScoopIoLoop *loop);
bool scoop_io_tcp_try_transfer(ScoopIoEndpoint *endpoint, int64_t id, void *bytes, int64_t count,
                               bool writing, ScoopIoEvent *result);

#endif
