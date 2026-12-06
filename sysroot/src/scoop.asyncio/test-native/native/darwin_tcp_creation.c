#include "../../native/darwin/endpoint.h"
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <string.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>

int scoop_io_tcp_listen(ScoopIoLoop *, int64_t, struct ScoopSocketAddress, int, bool);
int scoop_io_tcp_connect(ScoopIoLoop *, int64_t, struct ScoopSocketAddress);
int scoop_io_tcp_accept(ScoopIoEndpoint *, ScoopIoLoop *, int64_t);
void scoop_io_accept_cancel(ScoopIoEndpoint *, int64_t);
int scoop_io_tcp_close(ScoopIoEndpoint *, int64_t);
ScoopIoSocketName scoop_io_tcp_address(ScoopIoEndpoint *, bool);

typedef struct {
    ScoopIoLoop *loop;
    ScoopIoEndpoint *listener, *stream;
    int peer;
} TcpFixture;

static int64_t milliseconds(void) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    return (int64_t)now.tv_sec * 1000 + now.tv_nsec / 1000000;
}

static int next_event(ScoopIoLoop *loop, int64_t id, ScoopIoEvent *event) {
    int64_t end = milliseconds() + 3000;
    do {
        if (scoop_io_loop_poll(loop, false).code)
            return __LINE__;
        ScoopIoBatch batch = scoop_io_loop_take_batch(loop);
        if (batch.count) {
            if (batch.count != 1 || batch.records[0].id != id)
                return __LINE__;
            *event = batch.records[0];
            return 0;
        }
        struct pollfd ready = {.fd = scoop_io_loop_descriptor(loop), .events = POLLIN};
        if (poll(&ready, 1, 100) < 0 && errno != EINTR)
            return __LINE__;
    } while (milliseconds() < end);
    return __LINE__;
}

static int close_endpoint(ScoopIoEndpoint **endpoint) {
    if (!*endpoint)
        return 0;
    ScoopIoLoop *loop = (*endpoint)->loop;
    if (scoop_io_tcp_close(*endpoint, 99))
        return __LINE__;
    *endpoint = NULL;
    ScoopIoEvent event;
    if (next_event(loop, 99, &event) || event.kind != SCOOP_IO_DONE)
        return __LINE__;
    return 0;
}

static void barrier(void *context) { (void)context; }

static int cleanup(TcpFixture *fixture) {
    int status = 0;
    if (fixture->peer >= 0 && close(fixture->peer))
        status = __LINE__;
    if (close_endpoint(&fixture->stream))
        status = __LINE__;
    if (close_endpoint(&fixture->listener))
        status = __LINE__;
    if (fixture->loop) {
        dispatch_sync_f(fixture->loop->queue, NULL, barrier);
        scoop_io_loop_rearm(fixture->loop, false);
        if (scoop_io_loop_destroy(fixture->loop).code)
            status = __LINE__;
    }
    return status;
}

static int listen_fixture(TcpFixture *fixture, bool ipv6) {
    ScoopIoCreated result = scoop_io_loop_create();
    if (result.status.code)
        return __LINE__;
    fixture->loop = result.pointer;
    struct ScoopSocketAddress address =
        ipv6 ? (struct ScoopSocketAddress){.family = 6, .d = 1}
             : (struct ScoopSocketAddress){.family = 4, .a = UINT32_C(0x7f000001)};
    if (scoop_io_tcp_listen(fixture->loop, 1, address, 32, false))
        return __LINE__;
    ScoopIoEvent event;
    if (next_event(fixture->loop, 1, &event) || event.kind != SCOOP_IO_RESOURCE)
        return __LINE__;
    fixture->listener = event.resource;
    return 0;
}

static int connect_client(TcpFixture *fixture) {
    ScoopIoSocketName name = scoop_io_tcp_address(fixture->listener, false);
    if (name.status.code)
        return __LINE__;
    struct sockaddr_storage address;
    socklen_t length = scoop_socket_address_encode(name.address, &address);
    if (!length)
        return __LINE__;
    fixture->peer = socket(((struct sockaddr *)&address)->sa_family, SOCK_STREAM, 0);
    if (fixture->peer < 0)
        return __LINE__;
    struct timeval timeout = {.tv_sec = 1};
    if (setsockopt(fixture->peer, SOL_SOCKET, SO_RCVTIMEO, &timeout, sizeof(timeout)) ||
        connect(fixture->peer, (struct sockaddr *)&address, length))
        return __LINE__;
    return 0;
}

static int reset_peer(TcpFixture *fixture) {
    struct linger reset = {.l_onoff = 1, .l_linger = 0};
    if (setsockopt(fixture->peer, SOL_SOCKET, SO_LINGER, &reset, sizeof(reset)))
        return __LINE__;
    int status = close(fixture->peer);
    fixture->peer = -1;
    return status ? __LINE__ : 0;
}

static int accept_one(TcpFixture *fixture, int64_t id) {
    if (scoop_io_tcp_accept(fixture->listener, fixture->loop, id))
        return __LINE__;
    ScoopIoEvent event;
    if (next_event(fixture->loop, id, &event) || event.kind != SCOOP_IO_RESOURCE)
        return __LINE__;
    fixture->stream = event.resource;
    return 0;
}

#define CHECK(condition)                                                                           \
    do {                                                                                           \
        if (!(condition)) {                                                                        \
            status = __LINE__;                                                                     \
            goto finish;                                                                           \
        }                                                                                          \
    } while (0)

int scoop_test_darwin_tcp_reset_addresses(bool ipv6) {
    TcpFixture fixture = {.peer = -1};
    int status = 0;
    CHECK(!listen_fixture(&fixture, ipv6) && !connect_client(&fixture));
    struct sockaddr_storage client_address;
    socklen_t client_length = sizeof(client_address);
    CHECK(!getsockname(fixture.peer, (struct sockaddr *)&client_address, &client_length));
    struct ScoopSocketAddress expected_peer =
        scoop_socket_address_decode((struct sockaddr *)&client_address, client_length);
    struct ScoopSocketAddress expected_local =
        scoop_io_tcp_address(fixture.listener, false).address;
    CHECK(!accept_one(&fixture, 2));
    CHECK(fcntl(fixture.stream->fd, F_GETFD) & FD_CLOEXEC);
    int enabled = 0;
    socklen_t option_length = sizeof(enabled);
    CHECK(!getsockopt(fixture.stream->fd, SOL_SOCKET, SO_NOSIGPIPE, &enabled, &option_length) &&
          enabled == 1);
    CHECK(!reset_peer(&fixture));
    struct pollfd ready = {.fd = fixture.stream->fd, .events = POLLIN};
    CHECK(poll(&ready, 1, 1000) > 0);
    char byte;
    CHECK(recv(fixture.stream->fd, &byte, 1, 0) < 0 && errno == ECONNRESET);
    socklen_t peer_length = sizeof(client_address);
    CHECK(getpeername(fixture.stream->fd, (struct sockaddr *)&client_address, &peer_length) < 0);
    // Query only after reset, as a delayed managed stream constructor would.
    ScoopIoSocketName local = scoop_io_tcp_address(fixture.stream, false);
    ScoopIoSocketName peer = scoop_io_tcp_address(fixture.stream, true);
    CHECK(!local.status.code && !peer.status.code);
    CHECK(!memcmp(&local.address, &expected_local, sizeof(expected_local)));
    CHECK(!memcmp(&peer.address, &expected_peer, sizeof(expected_peer)));
finish: {
    int error = cleanup(&fixture);
    return status ? status : error;
}
}

int scoop_test_darwin_tcp_queued_resets(bool ipv6) {
    TcpFixture fixture = {.peer = -1};
    int status = 0;
    CHECK(!listen_fixture(&fixture, ipv6));
    for (unsigned i = 0; i < 8; i++)
        CHECK(!connect_client(&fixture) && !reset_peer(&fixture));
    CHECK(!connect_client(&fixture));
    CHECK(send(fixture.peer, "x", 1, 0) == 1);
    bool received = false;
    for (unsigned i = 0; i < 9; i++) {
        CHECK(!accept_one(&fixture, 10 + i));
        struct pollfd ready = {.fd = fixture.stream->fd, .events = POLLIN};
        CHECK(poll(&ready, 1, 1000) > 0);
        char byte = 0;
        ssize_t count = recv(fixture.stream->fd, &byte, 1, 0);
        if (count == 1) {
            CHECK(byte == 'x' && send(fixture.stream->fd, "y", 1, 0) == 1);
            CHECK(recv(fixture.peer, &byte, 1, 0) == 1 && byte == 'y');
            received = true;
        } else
            CHECK(count == 0 || (count < 0 && errno == ECONNRESET));
        CHECK(!close_endpoint(&fixture.stream));
        if (received)
            break;
    }
    CHECK(received);
    CHECK(!scoop_io_tcp_accept(fixture.listener, fixture.loop, 40));
    scoop_io_accept_cancel(fixture.listener, 40);
    ScoopIoEvent cancelled;
    CHECK(!next_event(fixture.loop, 40, &cancelled) && cancelled.kind == SCOOP_IO_DONE);
finish: {
    int error = cleanup(&fixture);
    return status ? status : error;
}
}

int scoop_test_darwin_tcp_connected_addresses(bool ipv6) {
    TcpFixture fixture = {.peer = -1};
    int status = 0;
    CHECK(!listen_fixture(&fixture, ipv6));
    struct ScoopSocketAddress expected_peer = scoop_io_tcp_address(fixture.listener, false).address;
    CHECK(!scoop_io_tcp_connect(fixture.loop, 2, expected_peer));
    ScoopIoEvent event;
    CHECK(!next_event(fixture.loop, 2, &event) && event.kind == SCOOP_IO_RESOURCE);
    fixture.stream = event.resource;
    struct sockaddr_storage peer_address;
    socklen_t peer_length = sizeof(peer_address);
    fixture.peer = accept(fixture.listener->fd, (struct sockaddr *)&peer_address, &peer_length);
    CHECK(fixture.peer >= 0);
    struct ScoopSocketAddress expected_local =
        scoop_socket_address_decode((struct sockaddr *)&peer_address, peer_length);
    CHECK(!reset_peer(&fixture));
    struct pollfd ready = {.fd = fixture.stream->fd, .events = POLLIN};
    CHECK(poll(&ready, 1, 1000) > 0);
    char byte;
    CHECK(recv(fixture.stream->fd, &byte, 1, 0) < 0 && errno == ECONNRESET);
    ScoopIoSocketName local = scoop_io_tcp_address(fixture.stream, false);
    ScoopIoSocketName peer = scoop_io_tcp_address(fixture.stream, true);
    CHECK(!local.status.code && !peer.status.code);
    CHECK(!memcmp(&local.address, &expected_local, sizeof(expected_local)));
    CHECK(!memcmp(&peer.address, &expected_peer, sizeof(expected_peer)));
finish: {
    int error = cleanup(&fixture);
    return status ? status : error;
}
}
