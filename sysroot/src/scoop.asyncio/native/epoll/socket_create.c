#include "endpoint.h"
#include <errno.h>
#include <unistd.h>

typedef enum { TCP_CONNECT, TCP_LISTEN, UDP_BIND, TCP_ACCEPT } SocketAction;
typedef struct {
    ScoopIoRequest request;
    ScoopIoEndpoint *endpoint, *listener;
    SocketAction action;
} SocketCreate;

static void finish(ScoopIoRequest *native) {
    SocketCreate *request = (void *)native;
    if (request->action == TCP_CONNECT) {
        request->endpoint->output = NULL;
        int status = scoop_io_endpoint_update(request->endpoint);
        if (status < 0)
            scoop_io_fail(native->loop, -status);
    }
    if (native->completion.event.kind != SCOOP_IO_RESOURCE) {
        scoop_io_watch_close(&request->endpoint->watch);
        free(request->endpoint);
    }
    if (request->listener)
        scoop_io_endpoint_finished(native, request->listener, false);
    else
        scoop_io_complete(native->loop, &native->completion, 0);
}

static void created(SocketCreate *request) {
    request->request.completion.event.kind = SCOOP_IO_RESOURCE;
    request->request.completion.event.resource = request->endpoint;
    scoop_io_request_end(&request->request);
}

static void accept_ready(ScoopIoRequest *native, uint32_t events) {
    (void)events;
    SocketCreate *request = (void *)native;
    int fd;
    do {
        fd = accept4(request->listener->watch.fd, NULL, NULL, SOCK_CLOEXEC | SOCK_NONBLOCK);
    } while (fd < 0 && errno == EINTR);
    if (fd < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
        int status = scoop_io_endpoint_update(request->listener);
        if (status < 0)
            scoop_io_request_error(native, -status);
        return;
    }
    if (fd >= 0)
        fd = scoop_socket_prepare(fd);
    request->endpoint->watch.fd = fd;
    if (fd < 0)
        scoop_io_request_error(native, errno);
    else
        created(request);
}

static void connect_ready(ScoopIoRequest *native, uint32_t events) {
    (void)events;
    SocketCreate *request = (void *)native;
    int error = 0;
    socklen_t length = sizeof(error);
    if (getsockopt(request->endpoint->watch.fd, SOL_SOCKET, SO_ERROR, &error, &length) < 0)
        error = errno;
    if (error)
        scoop_io_request_error(native, error);
    else
        created(request);
}

static void connect_start(SocketCreate *request, struct ScoopSocketAddress address) {
    struct sockaddr_storage native_address;
    socklen_t length = scoop_socket_address_encode(address, &native_address);
    if (!length) {
        scoop_io_request_error(&request->request, errno);
        return;
    }
    int fd = socket(((struct sockaddr *)&native_address)->sa_family,
                    SOCK_STREAM | SOCK_CLOEXEC | SOCK_NONBLOCK, 0);
    if (fd >= 0)
        fd = scoop_socket_prepare(fd);
    request->endpoint->watch.fd = fd;
    if (fd < 0) {
        scoop_io_request_error(&request->request, errno);
        return;
    }
    int status = connect(fd, (struct sockaddr *)&native_address, length);
    if (!status) {
        created(request);
        return;
    }
    int error = errno;
    if (error != EINPROGRESS && error != EALREADY && error != EINTR) {
        scoop_io_request_error(&request->request, error);
        return;
    }
    request->endpoint->output = &request->request;
    status = scoop_io_endpoint_update(request->endpoint);
    if (status < 0)
        scoop_io_request_error(&request->request, -status);
}

static int submit_create(ScoopIoLoop *loop, int64_t id, SocketAction action,
                         struct ScoopSocketAddress address, int backlog, bool reuse,
                         ScoopIoEndpoint *listener, ScoopIoLoop *target) {
    SocketCreate *request = calloc(1, sizeof(*request));
    if (!request)
        return -ENOMEM;
    request->endpoint = scoop_io_endpoint_new(target);
    if (!request->endpoint) {
        free(request);
        return -ENOMEM;
    }
    request->action = action;
    request->listener = listener;
    request->request.ready = action == TCP_ACCEPT ? accept_ready : connect_ready;
    request->request.finish = finish;
    scoop_io_request_init(&request->request, loop, id);
    if (listener) {
        listener->active++;
        listener->input = &request->request;
        accept_ready(&request->request, 0);
    } else if (action == TCP_CONNECT) {
        connect_start(request, address);
    } else {
        int fd = scoop_platform_socket_bind(address, action == UDP_BIND, reuse, backlog);
        request->endpoint->watch.fd = fd;
        int status = fd < 0 ? -errno : scoop_io_nonblocking(fd);
        if (status < 0)
            scoop_io_request_error(&request->request, -status);
        else
            created(request);
    }
    return 0;
}

int scoop_io_tcp_connect(ScoopIoLoop *loop, int64_t id, struct ScoopSocketAddress address) {
    return submit_create(loop, id, TCP_CONNECT, address, 0, false, NULL, loop);
}
int scoop_io_tcp_listen(ScoopIoLoop *loop, int64_t id, struct ScoopSocketAddress address,
                        int backlog, bool reuse) {
    return submit_create(loop, id, TCP_LISTEN, address, backlog, reuse, NULL, loop);
}
int scoop_io_udp_bind(ScoopIoLoop *loop, int64_t id, struct ScoopSocketAddress address,
                      bool reuse) {
    return submit_create(loop, id, UDP_BIND, address, 0, reuse, NULL, loop);
}
int scoop_io_tcp_accept(ScoopIoEndpoint *endpoint, ScoopIoLoop *target, int64_t id) {
    return submit_create(endpoint->loop, id, TCP_ACCEPT, (struct ScoopSocketAddress){0}, 0, false,
                         endpoint, target);
}
void scoop_io_tcp_connect_cancel(ScoopIoLoop *loop, int64_t id) {
    scoop_io_request_cancel(loop, id);
}
void scoop_io_accept_cancel(ScoopIoEndpoint *endpoint, int64_t id) {
    scoop_io_endpoint_cancel(endpoint, id);
}
