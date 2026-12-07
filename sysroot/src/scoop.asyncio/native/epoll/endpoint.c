#include "endpoint.h"
#include <errno.h>
#include <fcntl.h>
#include <stddef.h>
#include <unistd.h>

static void ready(ScoopIoWatch *watch, uint32_t events) {
    ScoopIoEndpoint *endpoint = (void *)((char *)watch - offsetof(ScoopIoEndpoint, watch));
    if (endpoint->input && (events & (EPOLLIN | EPOLLERR | EPOLLHUP | EPOLLRDHUP)))
        endpoint->input->ready(endpoint->input, events);
    if (endpoint->output && (events & (EPOLLOUT | EPOLLERR | EPOLLHUP)))
        endpoint->output->ready(endpoint->output, events);
}

ScoopIoEndpoint *scoop_io_endpoint_new(ScoopIoLoop *loop) {
    ScoopIoEndpoint *endpoint = calloc(1, sizeof(*endpoint));
    if (endpoint) {
        endpoint->loop = loop;
        endpoint->watch = (ScoopIoWatch){.loop = loop, .fd = -1, .ready = ready};
    }
    return endpoint;
}

int scoop_io_nonblocking(int fd) {
    int flags = fcntl(fd, F_GETFL);
    if (flags < 0 || fcntl(fd, F_SETFL, flags | O_NONBLOCK) < 0)
        return -errno;
    return 0;
}

int scoop_io_endpoint_update(ScoopIoEndpoint *endpoint) {
    uint32_t events = endpoint->input ? EPOLLIN | EPOLLRDHUP : 0;
    if (endpoint->output)
        events |= EPOLLOUT;
    return scoop_io_watch_update(&endpoint->watch, events);
}

void scoop_io_endpoint_idle(ScoopIoEndpoint *endpoint) {
    if (endpoint->closing && !endpoint->active) {
        int status = scoop_io_watch_close(&endpoint->watch);
        scoop_io_complete(endpoint->loop, &endpoint->completion, status);
    }
}

void scoop_io_endpoint_finished(ScoopIoRequest *request, ScoopIoEndpoint *endpoint, bool writing) {
    if (writing)
        endpoint->output = NULL;
    else
        endpoint->input = NULL;
    endpoint->active--;
    int status = scoop_io_endpoint_update(endpoint);
    if (status < 0)
        scoop_io_fail(endpoint->loop, -status);
    scoop_io_complete(request->loop, &request->completion, 0);
    scoop_io_endpoint_idle(endpoint);
}

void scoop_io_endpoint_cancel(ScoopIoEndpoint *endpoint, int64_t id) {
    scoop_io_request_cancel(endpoint->loop, id);
}

int scoop_io_endpoint_close(ScoopIoEndpoint *endpoint, int64_t id) {
    endpoint->completion.event.id = id;
    endpoint->closing = true;
    // Cancellation can finish synchronously; retain the endpoint through both directions.
    endpoint->active++;
    if (endpoint->input)
        scoop_io_request_cancel(endpoint->loop, endpoint->input->completion.event.id);
    if (endpoint->output)
        scoop_io_request_cancel(endpoint->loop, endpoint->output->completion.event.id);
    endpoint->active--;
    scoop_io_endpoint_idle(endpoint);
    return 0;
}

int scoop_io_tcp_close(ScoopIoEndpoint *endpoint, int64_t id) {
    return scoop_io_endpoint_close(endpoint, id);
}

int scoop_io_udp_close(ScoopIoEndpoint *endpoint, int64_t id) {
    return scoop_io_endpoint_close(endpoint, id);
}

ScoopIoSocketName scoop_io_tcp_address(ScoopIoEndpoint *endpoint, bool peer) {
    struct sockaddr_storage address;
    socklen_t length = sizeof(address);
    int status = peer ? getpeername(endpoint->watch.fd, (struct sockaddr *)&address, &length)
                      : getsockname(endpoint->watch.fd, (struct sockaddr *)&address, &length);
    int error = status < 0 ? errno : 0;
    ScoopIoSocketName result = {.status = scoop_io_errno(-error)};
    if (!error)
        result.address = scoop_socket_address_decode((struct sockaddr *)&address, length);
    return result;
}

ScoopIoSocketName scoop_io_udp_address(ScoopIoEndpoint *endpoint) {
    return scoop_io_tcp_address(endpoint, false);
}
