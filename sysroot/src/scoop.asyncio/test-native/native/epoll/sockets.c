#include "loop_test.h"

static int connected_pair(ScoopIoLoop *loop, ScoopIoEndpoint **client, ScoopIoEndpoint **server) {
    ScoopIoEvent event;
    CHECK(!scoop_io_tcp_listen(loop, 1, loopback(), 16, false));
    CHECK(!receive_events(loop, &event, 1) && event.kind == SCOOP_IO_RESOURCE);
    ScoopIoEndpoint *listener = event.resource;
    ScoopIoSocketName address = scoop_io_tcp_address(listener, false);
    CHECK(!address.status.code && address.address.port > 0);
    CHECK(!scoop_io_tcp_accept(listener, loop, 2));
    CHECK(!scoop_io_tcp_connect(loop, 3, address.address));
    ScoopIoEvent events[2];
    CHECK(!receive_events(loop, events, 2));
    CHECK(events[0].kind == SCOOP_IO_RESOURCE && events[1].kind == SCOOP_IO_RESOURCE);
    *server = events[0].id == 2 ? events[0].resource : events[1].resource;
    *client = events[0].id == 3 ? events[0].resource : events[1].resource;
    CHECK(!scoop_io_tcp_close(listener, 4));
    CHECK(!receive_events(loop, &event, 1) && event.kind == SCOOP_IO_DONE);
    return 0;
}

int scoop_test_epoll_tcp(void) {
    ScoopIoLoop *loop = scoop_io_loop_create().pointer;
    CHECK(loop);
    ScoopIoEndpoint *client, *server;
    CHECK(!connected_pair(loop, &client, &server));
    char input[8] = {0};
    CHECK(!scoop_io_tcp_read(server, 10, input, sizeof(input)));
    CHECK(server->watch.events & EPOLLIN);
    CHECK(send(client->watch.fd, "first", 5, MSG_NOSIGNAL) == 5);
    scoop_io_read_cancel(server, 10);
    CHECK(!server->watch.events);
    ScoopIoEvent event;
    CHECK(!receive_events(loop, &event, 1));
    CHECK(event.id == 10 && event.kind == SCOOP_IO_POSIX_ERROR && event.code == ECANCELED);
    CHECK(input[0] == 0);
    CHECK(!scoop_io_tcp_read(server, 10, input, sizeof(input)));
    CHECK(!receive_events(loop, &event, 1));
    CHECK(event.id == 10 && event.kind == SCOOP_IO_BYTES && event.count == 5);
    CHECK(!memcmp(input, "first", 5));
    // A cancellation after the actual read must not create a second completion.
    scoop_io_read_cancel(server, 10);
    CHECK(!scoop_io_loop_poll(loop, false).code);
    CHECK(!scoop_io_loop_take_batch(loop).count);
    CHECK(!scoop_io_tcp_shutdown(client, 11));
    CHECK(!receive_events(loop, &event, 1) && event.kind == SCOOP_IO_DONE);
    CHECK(!scoop_io_tcp_read(server, 12, input, sizeof(input)));
    CHECK(!receive_events(loop, &event, 1) && event.kind == SCOOP_IO_EOF);
    CHECK(!scoop_io_tcp_read(server, 12, input, sizeof(input)));
    CHECK(!receive_events(loop, &event, 1) && event.kind == SCOOP_IO_EOF);
    CHECK(!scoop_io_tcp_close(client, 13));
    CHECK(!scoop_io_tcp_close(server, 14));
    ScoopIoEvent closed[2];
    CHECK(!receive_events(loop, closed, 2));
    CHECK(closed[0].kind == SCOOP_IO_DONE && closed[1].kind == SCOOP_IO_DONE);
    return finish_loop(loop);
}

int scoop_test_epoll_backpressure(void) {
    ScoopIoLoop *loop = scoop_io_loop_create().pointer;
    CHECK(loop);
    ScoopIoEndpoint *client, *server;
    CHECK(!connected_pair(loop, &client, &server));
    int capacity = 4096;
    CHECK(!setsockopt(client->watch.fd, SOL_SOCKET, SO_SNDBUF, &capacity, sizeof(capacity)));
    char bytes[32768] = {0};
    ScoopIoEvent result;
    int64_t sent = 0;
    while (scoop_io_tcp_try_transfer(client, 20, bytes, sizeof(bytes), true, &result)) {
        CHECK(result.kind == SCOOP_IO_BYTES && result.count > 0);
        sent += result.count;
    }
    CHECK(sent > 0);
    // TCP ACKs can free some space between two sends; wait until an actual request is pending.
    while (!client->output) {
        CHECK(!scoop_io_tcp_write(client, 21, bytes, sizeof(bytes)));
        if (!client->output) {
            CHECK(!receive_events(loop, &result, 1));
            CHECK(result.kind == SCOOP_IO_BYTES && result.count > 0);
        }
    }
    char input = 0;
    CHECK(!scoop_io_tcp_read(client, 22, &input, 1));
    CHECK(client->input && client->output);
    CHECK((client->watch.events & (EPOLLIN | EPOLLOUT)) == (EPOLLIN | EPOLLOUT));
    scoop_io_tcp_write_cancel(client, 21);
    CHECK(client->input && !client->output && !(client->watch.events & EPOLLOUT));
    ScoopIoEvent event;
    CHECK(!receive_events(loop, &event, 1));
    CHECK(event.id == 21 && event.kind == SCOOP_IO_POSIX_ERROR && event.code == ECANCELED);
    CHECK(send(server->watch.fd, "r", 1, MSG_NOSIGNAL) == 1);
    CHECK(!receive_events(loop, &event, 1));
    CHECK(event.id == 22 && event.kind == SCOOP_IO_BYTES && event.count == 1 && input == 'r');
    CHECK(!scoop_io_tcp_read(client, 23, &input, 1));
    CHECK(!scoop_io_tcp_close(client, 24));
    ScoopIoEvent closed[2];
    CHECK(!receive_events(loop, closed, 2));
    CHECK(closed[0].id == 23 && closed[0].code == ECANCELED);
    CHECK(closed[1].id == 24 && closed[1].kind == SCOOP_IO_DONE);
    CHECK(!scoop_io_tcp_close(server, 25));
    CHECK(!receive_events(loop, &event, 1) && event.kind == SCOOP_IO_DONE);
    return finish_loop(loop);
}

int scoop_test_epoll_udp(void) {
    ScoopIoLoop *loop = scoop_io_loop_create().pointer;
    CHECK(loop);
    ScoopIoEvent event;
    CHECK(!scoop_io_udp_bind(loop, 30, loopback(), false));
    CHECK(!receive_events(loop, &event, 1) && event.kind == SCOOP_IO_RESOURCE);
    ScoopIoEndpoint *receiver = event.resource;
    struct ScoopSocketAddress address = scoop_io_tcp_address(receiver, false).address;
    CHECK(!scoop_io_udp_bind(loop, 31, loopback(), false));
    CHECK(!receive_events(loop, &event, 1) && event.kind == SCOOP_IO_RESOURCE);
    ScoopIoEndpoint *sender = event.resource;
    char bytes[3];
    CHECK(!scoop_io_udp_receive(receiver, 32, bytes, sizeof(bytes)));
    CHECK(!scoop_io_udp_send(sender, 33, "abcde", 5, address));
    ScoopIoEvent events[2];
    CHECK(!receive_events(loop, events, 2));
    ScoopIoEvent received = events[0].id == 32 ? events[0] : events[1];
    CHECK(received.kind == SCOOP_IO_DATAGRAM && !memcmp(bytes, "abc", 3));
    struct ScoopDatagram packet = scoop_io_udp_take_packet(received.resource);
    CHECK(packet.count == 3 && packet.truncated && packet.source.port > 0);
    CHECK(!scoop_io_udp_receive(receiver, 34, bytes, sizeof(bytes)));
    CHECK(!scoop_io_udp_send(sender, 35, "", 0, address));
    CHECK(!receive_events(loop, events, 2));
    received = events[0].id == 34 ? events[0] : events[1];
    CHECK(received.kind == SCOOP_IO_DATAGRAM);
    packet = scoop_io_udp_take_packet(received.resource);
    CHECK(packet.count == 0 && !packet.truncated);
    CHECK(!scoop_io_udp_close(receiver, 36));
    CHECK(!scoop_io_udp_close(sender, 37));
    CHECK(!receive_events(loop, events, 2));
    return finish_loop(loop);
}
