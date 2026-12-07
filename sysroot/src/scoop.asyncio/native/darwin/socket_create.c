#include "endpoint.h"
#include <errno.h>
#include <unistd.h>

typedef enum { TCP_CONNECT, TCP_LISTEN, UDP_BIND, TCP_ACCEPT } SocketAction;
typedef struct {
    ScoopIoWait wait;
    ScoopIoEndpoint *endpoint, *listener;
    struct ScoopSocketAddress address;
    SocketAction action;
    int backlog;
    bool reuse;
} SocketCreate;

static void create_finish(ScoopIoWait *wait) {
    SocketCreate *request = (void *)wait;
    ScoopIoEndpoint *listener = request->listener;
    if (request->wait.request.completion.event.kind != SCOOP_IO_RESOURCE) {
        if (request->endpoint->fd >= 0)
            close(request->endpoint->fd);
        free(request->endpoint);
    }
    if (listener)
        scoop_io_endpoint_finished(wait, listener, false);
    else
        scoop_io_request_finish(&wait->request);
}

static void create_cancel(ScoopIoRequest *request) { scoop_io_wait_end((void *)request); }

static void created(SocketCreate *request) {
    request->wait.request.completion.event.kind = SCOOP_IO_RESOURCE;
    request->wait.request.completion.event.resource = request->endpoint;
    scoop_io_wait_end(&request->wait);
}

// A positive result keeps the write source armed until the peer is actually connected.
static int connect_addresses(ScoopIoEndpoint *endpoint, bool can_wait) {
    for (unsigned peer = 0; peer < 2; peer++) {
        struct sockaddr_storage name;
        socklen_t length = sizeof(name);
        int status = peer ? getpeername(endpoint->fd, (struct sockaddr *)&name, &length)
                          : getsockname(endpoint->fd, (struct sockaddr *)&name, &length);
        if (status < 0) {
            int error = errno, connection_error = 0;
            socklen_t error_length = sizeof(connection_error);
            if (peer) {
                if (getsockopt(endpoint->fd, SOL_SOCKET, SO_ERROR, &connection_error,
                               &error_length) < 0)
                    return -errno;
                if (can_wait && (connection_error == EINPROGRESS || connection_error == EALREADY ||
                                 connection_error == EINTR))
                    return 1;
                if (connection_error)
                    return -connection_error;
                if (can_wait && (error == EINVAL || error == ENOTCONN))
                    return 1;
            }
            return -error;
        }
        struct ScoopSocketAddress address =
            scoop_socket_address_decode((struct sockaddr *)&name, length);
        if (!address.family)
            return -errno;
        if (peer)
            endpoint->tcp_peer = address;
        else
            endpoint->tcp_local = address;
    }
    endpoint->tcp_addresses = true;
    return 0;
}

static void connected(void *context) {
    SocketCreate *request = context;
    if (request->wait.ended)
        return;
    int error = 0;
    socklen_t length = sizeof(error);
    if (getsockopt(request->endpoint->fd, SOL_SOCKET, SO_ERROR, &error, &length) < 0)
        error = errno;
    if (error == EINPROGRESS || error == EALREADY || error == EINTR)
        return;
    if (error && error != EISCONN)
        scoop_io_wait_error(&request->wait, error);
    else {
        int status = connect_addresses(request->endpoint, true);
        if (status < 0)
            scoop_io_wait_error(&request->wait, -status);
        else if (!status)
            created(request);
    }
}

static bool accept_retry(SocketCreate *request) {
    ScoopIoRequest *native = &request->wait.request;
    pthread_mutex_lock(&native->loop->mutex);
    bool cancelled = native->cancelled;
    pthread_mutex_unlock(&native->loop->mutex);
    if (cancelled)
        scoop_io_wait_end(&request->wait);
    return !cancelled;
}

static void accept_ready(void *context) {
    SocketCreate *request = context;
    if (request->wait.ended)
        return;
    for (;;) {
        struct sockaddr_storage peer, local;
        socklen_t peer_length = sizeof(peer), local_length = sizeof(local);
        int fd;
        do {
            peer_length = sizeof(peer);
            fd = accept(request->listener->fd, (struct sockaddr *)&peer, &peer_length);
        } while (fd < 0 && errno == EINTR);
        if (fd < 0) {
            int error = errno;
            if (error == ECONNABORTED || error == ECONNRESET) {
                if (!accept_retry(request))
                    return;
                continue;
            }
            if (error != EAGAIN && error != EWOULDBLOCK)
                scoop_io_wait_error(&request->wait, error);
            else if (!request->wait.count) {
                int status =
                    scoop_io_wait_fd(&request->wait, request->listener->fd, false, accept_ready);
                if (status < 0)
                    scoop_io_wait_error(&request->wait, -status);
            }
            return;
        }
        if (!peer_length) {
            close(fd);
            if (!accept_retry(request))
                return;
            continue;
        }
        request->endpoint->fd = fd;
        int connection_error = 0;
        socklen_t error_length = sizeof(connection_error);
        if (getsockopt(fd, SOL_SOCKET, SO_ERROR, &connection_error, &error_length) < 0) {
            scoop_io_wait_error(&request->wait, errno);
            return;
        }
        if (connection_error) {
            close(fd);
            request->endpoint->fd = -1;
            if (!accept_retry(request))
                return;
            continue;
        }
        // prepare consumes fd on failure; SO_NOSIGPIPE is inherited from the listener.
        fd = scoop_socket_prepare_accepted(fd);
        request->endpoint->fd = fd;
        if (fd < 0) {
            scoop_io_wait_error(&request->wait, errno);
            return;
        }
        int status = scoop_io_nonblocking(fd);
        if (status < 0) {
            scoop_io_wait_error(&request->wait, -status);
            return;
        }
        if (getsockname(fd, (struct sockaddr *)&local, &local_length) < 0) {
            int error = errno;
            if (error == EINVAL || error == ENOTCONN || error == ECONNABORTED ||
                error == ECONNRESET) {
                close(fd);
                request->endpoint->fd = -1;
                if (!accept_retry(request))
                    return;
                continue;
            }
            scoop_io_wait_error(&request->wait, error);
            return;
        }
        request->endpoint->tcp_peer =
            scoop_socket_address_decode((struct sockaddr *)&peer, peer_length);
        if (!request->endpoint->tcp_peer.family) {
            scoop_io_wait_error(&request->wait, errno);
            return;
        }
        request->endpoint->tcp_local =
            scoop_socket_address_decode((struct sockaddr *)&local, local_length);
        if (!request->endpoint->tcp_local.family) {
            scoop_io_wait_error(&request->wait, errno);
            return;
        }
        request->endpoint->tcp_addresses = true;
        created(request);
        return;
    }
}

static void start_connect(SocketCreate *request) {
    struct sockaddr_storage address;
    socklen_t length = scoop_socket_address_encode(request->address, &address);
    if (!length) {
        scoop_io_wait_error(&request->wait, errno);
        return;
    }
    int fd = socket(((struct sockaddr *)&address)->sa_family, SOCK_STREAM, 0);
    if (fd >= 0)
        fd = scoop_socket_prepare(fd);
    request->endpoint->fd = fd;
    if (fd < 0) {
        scoop_io_wait_error(&request->wait, errno);
        return;
    }
    int status = scoop_io_nonblocking(fd);
    if (status < 0) {
        scoop_io_wait_error(&request->wait, -status);
        return;
    }
    if (connect(fd, (struct sockaddr *)&address, length) == 0) {
        status = connect_addresses(request->endpoint, false);
        if (status < 0)
            scoop_io_wait_error(&request->wait, -status);
        else
            created(request);
        return;
    }
    int error = errno;
    if (error != EINPROGRESS && error != EINTR) {
        scoop_io_wait_error(&request->wait, error);
        return;
    }
    status = scoop_io_wait_fd(&request->wait, fd, true, connected);
    if (status < 0)
        scoop_io_wait_error(&request->wait, -status);
}

static void create_start(void *context) {
    SocketCreate *request = context;
    ScoopIoLoop *loop = request->wait.request.loop;
    if (request->listener) {
        request->listener->active++;
        request->listener->input = &request->wait;
    }
    if (!scoop_io_request_start(&request->wait.request))
        scoop_io_wait_end(&request->wait);
    else if (request->action == TCP_CONNECT)
        start_connect(request);
    else if (request->action == TCP_ACCEPT)
        accept_ready(request);
    else {
        int fd = scoop_platform_socket_bind(request->address, request->action == UDP_BIND,
                                            request->reuse, request->backlog);
        request->endpoint->fd = fd;
        int status = fd < 0 ? -errno : scoop_io_nonblocking(fd);
        if (status < 0)
            scoop_io_wait_error(&request->wait, -status);
        else
            created(request);
    }
    scoop_io_action_end(loop);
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
    request->wait.finish = create_finish;
    request->action = action;
    request->address = address;
    request->backlog = backlog;
    request->reuse = reuse;
    request->listener = listener;
    scoop_io_request_submit(&request->wait.request, loop, id, create_start, create_cancel);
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
