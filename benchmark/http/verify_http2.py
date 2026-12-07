"""Verify HTTP/2 status, headers, bodies and multiplexing against an independent peer."""

import socket

from common import CASES, DATE, JSON_BYTES


def preflight_http2(port):
    from h2.config import H2Configuration
    from h2.connection import H2Connection
    from h2.events import (
        ConnectionTerminated,
        DataReceived,
        ResponseReceived,
        StreamEnded,
        StreamReset,
    )

    connection = H2Connection(config=H2Configuration(client_side=True, header_encoding="utf-8"))
    connection.initiate_connection()
    records = {}
    with socket.create_connection(("127.0.0.1", port), timeout=5) as transport:
        transport.sendall(connection.data_to_send())
        # A single batch shares the compression context and exercises interleaved streams.
        for repeat in range(2):
            for case in CASES:
                method = "POST" if case == "echo" else "GET"
                expected = {
                    "plaintext": b"Hello, World!",
                    "small": b"x" * 1024,
                    "large": b"x" * 65536,
                    "json": JSON_BYTES,
                    "echo": bytes((index * 17 + repeat) % 256 for index in range(1024)),
                }[case]
                stream = connection.get_next_available_stream_id()
                fields = [
                    (":method", method),
                    (":scheme", "http"),
                    (":authority", f"127.0.0.1:{port}"),
                    (":path", "/" + case),
                ]
                if method == "POST":
                    fields += [
                        ("content-type", "application/octet-stream"),
                        ("content-length", str(len(expected))),
                    ]
                connection.send_headers(stream, fields, end_stream=method != "POST")
                if method == "POST":
                    connection.send_data(stream, expected, end_stream=True)
                records[stream] = {
                    "case": case,
                    "expected": expected,
                    "body": bytearray(),
                    "head": None,
                }
        transport.sendall(connection.data_to_send())
        ended = set()
        while len(ended) < len(records):
            data = transport.recv(65536)
            if not data:
                raise RuntimeError("HTTP/2 peer ended before completing the verification batch")
            for event in connection.receive_data(data):
                if isinstance(event, ResponseReceived):
                    records[event.stream_id]["head"] = dict(event.headers)
                elif isinstance(event, DataReceived):
                    records[event.stream_id]["body"].extend(event.data)
                    connection.acknowledge_received_data(
                        event.flow_controlled_length, event.stream_id
                    )
                elif isinstance(event, StreamEnded):
                    ended.add(event.stream_id)
                elif isinstance(event, (ConnectionTerminated, StreamReset)):
                    raise RuntimeError(f"HTTP/2 verification failed: {event}")
            output = connection.data_to_send()
            if output:
                transport.sendall(output)
    for record in records.values():
        head = record["head"]
        expected_type = {
            "plaintext": "text/plain; charset=utf-8",
            "json": "application/json",
        }.get(record["case"], "application/octet-stream")
        assert head is not None and head[":status"] == "200", record
        assert head["content-type"] == expected_type and head["date"] == DATE, record
        assert int(head["content-length"]) == len(record["expected"]), record
        assert bytes(record["body"]) == record["expected"], record
    return list(records)
