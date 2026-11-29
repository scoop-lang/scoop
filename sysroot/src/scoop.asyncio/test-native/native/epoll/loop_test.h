#ifndef SCOOP_TEST_EPOLL_LOOP_H
#define SCOOP_TEST_EPOLL_LOOP_H

#include "../../../native/epoll/endpoint.h"
#include <errno.h>
#include <poll.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

#define CHECK(condition)                                                                           \
    do {                                                                                           \
        if (!(condition)) {                                                                        \
            fprintf(stderr, "%s:%d: %s (errno=%d)\n", __FILE__, __LINE__, #condition, errno);      \
            return __LINE__;                                                                       \
        }                                                                                          \
    } while (0)

int scoop_io_tcp_connect(ScoopIoLoop *, int64_t, struct ScoopSocketAddress);
int scoop_io_tcp_listen(ScoopIoLoop *, int64_t, struct ScoopSocketAddress, int, bool);
int scoop_io_tcp_accept(ScoopIoEndpoint *, ScoopIoLoop *, int64_t);
int scoop_io_tcp_read(ScoopIoEndpoint *, int64_t, void *, int64_t);
int scoop_io_tcp_write(ScoopIoEndpoint *, int64_t, void *, int64_t);
int scoop_io_tcp_shutdown(ScoopIoEndpoint *, int64_t);
int scoop_io_tcp_close(ScoopIoEndpoint *, int64_t);
void scoop_io_read_cancel(ScoopIoEndpoint *, int64_t);
void scoop_io_tcp_write_cancel(ScoopIoEndpoint *, int64_t);
ScoopIoSocketName scoop_io_tcp_address(ScoopIoEndpoint *, bool);
int scoop_io_udp_bind(ScoopIoLoop *, int64_t, struct ScoopSocketAddress, bool);
int scoop_io_udp_receive(ScoopIoEndpoint *, int64_t, void *, int64_t);
int scoop_io_udp_send(ScoopIoEndpoint *, int64_t, void *, int64_t, struct ScoopSocketAddress);
int scoop_io_udp_close(ScoopIoEndpoint *, int64_t);
struct ScoopDatagram scoop_io_udp_take_packet(struct ScoopDatagram *);

static inline int receive_events(ScoopIoLoop *loop, ScoopIoEvent *out, int wanted) {
    int count = 0;
    while (count < wanted) {
        scoop_io_loop_rearm(loop, false);
        struct pollfd descriptor = {.fd = scoop_io_loop_descriptor(loop), .events = POLLIN};
        int status;
        do {
            status = poll(&descriptor, 1, 5000);
        } while (status < 0 && errno == EINTR);
        CHECK(status == 1 && descriptor.revents == POLLIN);
        CHECK(scoop_io_loop_poll(loop, false).code == 0);
        ScoopIoBatch batch = scoop_io_loop_take_batch(loop);
        CHECK(count + batch.count <= wanted);
        for (int64_t i = 0; i < batch.count; i++)
            out[count++] = batch.records[i];
    }
    return 0;
}

static inline int finish_loop(ScoopIoLoop *loop) {
    scoop_io_loop_rearm(loop, false);
    CHECK(scoop_io_loop_idle(loop));
    CHECK(scoop_io_loop_destroy(loop).code == 0);
    return 0;
}

static inline struct ScoopSocketAddress loopback(void) {
    return (struct ScoopSocketAddress){.family = 4, .a = 0x7f000001};
}

int scoop_test_epoll_timers(void);
int scoop_test_epoll_notifications(void);
int scoop_test_epoll_tcp(void);
int scoop_test_epoll_backpressure(void);
int scoop_test_epoll_udp(void);
int scoop_test_epoll_workers(void);

#endif
