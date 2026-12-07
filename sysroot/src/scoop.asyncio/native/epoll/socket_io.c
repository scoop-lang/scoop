#include "endpoint.h"
#include <errno.h>
#include <limits.h>
#include <sys/uio.h>

typedef enum { TCP_READ, TCP_WRITE, TCP_SHUTDOWN, UDP_READ, UDP_WRITE } SocketAction;
typedef struct {
    ScoopIoRequest request;
    ScoopIoEndpoint *endpoint;
    SocketAction action;
    void *bytes;
    int64_t length;
    struct sockaddr_storage address;
    struct msghdr message;
    struct iovec vector;
    struct ScoopDatagram *packet;
} SocketIo;

static bool writing(SocketAction action) {
    return action == TCP_WRITE || action == TCP_SHUTDOWN || action == UDP_WRITE;
}

bool scoop_io_tcp_try_transfer(ScoopIoEndpoint *endpoint, int64_t id, void *bytes, int64_t count,
                               bool is_write, ScoopIoEvent *result) {
    *result = (ScoopIoEvent){.id = id, .kind = SCOOP_IO_BYTES};
    ssize_t transferred;
    if (!is_write && (endpoint->eof || endpoint->read_error)) {
        transferred = 0;
        if (endpoint->read_error) {
            result->kind = SCOOP_IO_POSIX_ERROR;
            result->code = endpoint->read_error;
            return true;
        }
    } else {
        size_t prefix = count > INT_MAX ? INT_MAX : (size_t)count;
        do {
            transferred = is_write ? send(endpoint->watch.fd, bytes, prefix, MSG_NOSIGNAL)
                                   : recv(endpoint->watch.fd, bytes, prefix, 0);
        } while (transferred < 0 && errno == EINTR);
        if (transferred < 0 && (errno == EAGAIN || errno == EWOULDBLOCK))
            return false;
        if (transferred < 0) {
            result->kind = SCOOP_IO_POSIX_ERROR;
            result->code = errno;
            if (!is_write)
                endpoint->read_error = errno;
            return true;
        }
    }
    result->count = transferred;
    if (!is_write && !transferred && count) {
        endpoint->eof = true;
        result->kind = SCOOP_IO_EOF;
    }
    return true;
}

static void finish(ScoopIoRequest *native) {
    SocketIo *request = (void *)native;
    if (native->completion.event.kind != SCOOP_IO_DATAGRAM)
        free(request->packet);
    scoop_io_endpoint_finished(native, request->endpoint, writing(request->action));
}

static void ready(ScoopIoRequest *native, uint32_t events) {
    (void)events;
    SocketIo *request = (void *)native;
    ScoopIoEndpoint *endpoint = request->endpoint;
    ScoopIoEvent *event = &native->completion.event;
    ssize_t count;
    if (request->action == TCP_READ || request->action == TCP_WRITE) {
        if (scoop_io_tcp_try_transfer(endpoint, event->id, request->bytes, request->length,
                                      writing(request->action), event)) {
            scoop_io_request_end(native);
            return;
        }
    } else {
        do {
            if (request->action == TCP_SHUTDOWN)
                count = shutdown(endpoint->watch.fd, SHUT_WR);
            else if (request->action == UDP_READ) {
                request->message.msg_namelen = sizeof(request->address);
                request->message.msg_flags = 0;
                count = recvmsg(endpoint->watch.fd, &request->message, 0);
            } else
                count = sendmsg(endpoint->watch.fd, &request->message, MSG_NOSIGNAL);
        } while (count < 0 && errno == EINTR);
        if (count >= 0) {
            event->count = count;
            if (request->action == UDP_READ) {
                request->packet->source = scoop_socket_address_decode(
                    (struct sockaddr *)&request->address, request->message.msg_namelen);
                if (!request->packet->source.family) {
                    scoop_io_request_error(native, errno);
                    return;
                }
                request->packet->count = count;
                request->packet->truncated = (request->message.msg_flags & MSG_TRUNC) != 0;
                event->kind = SCOOP_IO_DATAGRAM;
                event->resource = request->packet;
            } else if (request->action == UDP_WRITE)
                event->kind = SCOOP_IO_BYTES;
            scoop_io_request_end(native);
            return;
        }
        if (errno != EAGAIN && errno != EWOULDBLOCK) {
            scoop_io_request_error(native, errno);
            return;
        }
    }
    int status = scoop_io_endpoint_update(endpoint);
    if (status < 0)
        scoop_io_request_error(native, -status);
}

static int submit_transfer(ScoopIoEndpoint *endpoint, int64_t id, SocketAction action, void *bytes,
                           int64_t length, struct ScoopSocketAddress address) {
    SocketIo *request = calloc(1, sizeof(*request));
    if (!request)
        return -ENOMEM;
    if (action == UDP_READ) {
        request->packet = calloc(1, sizeof(*request->packet));
        if (!request->packet) {
            free(request);
            return -ENOMEM;
        }
    }
    request->endpoint = endpoint;
    request->action = action;
    request->bytes = bytes;
    request->length = length;
    request->vector = (struct iovec){.iov_base = bytes, .iov_len = (size_t)length};
    request->message = (struct msghdr){.msg_name = &request->address,
                                       .msg_namelen = sizeof(request->address),
                                       .msg_iov = &request->vector,
                                       .msg_iovlen = 1};
    if (action == UDP_WRITE) {
        request->message.msg_namelen = scoop_socket_address_encode(address, &request->address);
        if (!request->message.msg_namelen) {
            int error = errno;
            free(request);
            return -error;
        }
    }
    request->request.ready = ready;
    request->request.finish = finish;
    scoop_io_request_init(&request->request, endpoint->loop, id);
    endpoint->active++;
    if (writing(action))
        endpoint->output = &request->request;
    else
        endpoint->input = &request->request;
    ready(&request->request, 0);
    return 0;
}

int scoop_io_tcp_read(ScoopIoEndpoint *endpoint, int64_t id, void *bytes, int64_t count) {
    return submit_transfer(endpoint, id, TCP_READ, bytes, count, (struct ScoopSocketAddress){0});
}
int scoop_io_tcp_write(ScoopIoEndpoint *endpoint, int64_t id, void *bytes, int64_t count) {
    return submit_transfer(endpoint, id, TCP_WRITE, bytes, count, (struct ScoopSocketAddress){0});
}
int scoop_io_tcp_shutdown(ScoopIoEndpoint *endpoint, int64_t id) {
    return submit_transfer(endpoint, id, TCP_SHUTDOWN, NULL, 0, (struct ScoopSocketAddress){0});
}
int scoop_io_udp_receive(ScoopIoEndpoint *endpoint, int64_t id, void *bytes, int64_t count) {
    return submit_transfer(endpoint, id, UDP_READ, bytes, count, (struct ScoopSocketAddress){0});
}
int scoop_io_udp_send(ScoopIoEndpoint *endpoint, int64_t id, void *bytes, int64_t count,
                      struct ScoopSocketAddress address) {
    return submit_transfer(endpoint, id, UDP_WRITE, bytes, count, address);
}
void scoop_io_read_cancel(ScoopIoEndpoint *endpoint, int64_t id) {
    scoop_io_endpoint_cancel(endpoint, id);
}
void scoop_io_tcp_write_cancel(ScoopIoEndpoint *endpoint, int64_t id) {
    scoop_io_endpoint_cancel(endpoint, id);
}
void scoop_io_udp_receive_cancel(ScoopIoEndpoint *endpoint, int64_t id) {
    scoop_io_endpoint_cancel(endpoint, id);
}
void scoop_io_udp_send_cancel(ScoopIoEndpoint *endpoint, int64_t id) {
    scoop_io_endpoint_cancel(endpoint, id);
}
struct ScoopDatagram scoop_io_udp_take_packet(struct ScoopDatagram *packet) {
    struct ScoopDatagram value = *packet;
    free(packet);
    return value;
}
