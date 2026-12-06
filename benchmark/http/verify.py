"""Validate actual response bodies and connection reuse outside timed samples."""

import argparse
import concurrent.futures
import http.client
from contextlib import closing
from pathlib import Path

from common import CASES, VARIANTS, integers, preflight, save, start, stop, verify_response


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--workers", type=integers, default=[1, 4])
    parser.add_argument("--clients", type=int, default=32)
    parser.add_argument("--requests", type=int, default=20)
    parser.add_argument("--port", type=int, default=18081)
    args = parser.parse_args()
    args.output.mkdir(parents=True)
    results = []
    for workers in args.workers:
        for variant in VARIANTS:
            directory = args.output / f"{variant}-w{workers}"
            directory.mkdir()
            child, command = start(args.work, directory, variant, workers, args.port)
            try:
                checked = preflight(args.port)

                def client(index):
                    with closing(
                        http.client.HTTPConnection("127.0.0.1", args.port, timeout=15)
                    ) as connection:
                        for repeat in range(args.requests):
                            case = CASES[(index + repeat) % len(CASES)]
                            payload = bytes(
                                (offset + index + repeat) % 256 for offset in range(1024)
                            )
                            verify_response(connection, case, payload=payload)
                    return args.requests

                with concurrent.futures.ThreadPoolExecutor(max_workers=args.clients) as executor:
                    counts = list(executor.map(client, range(args.clients)))
                result = {
                    "variant": variant,
                    "workers": workers,
                    "status": "ok",
                    "command": command,
                    "responses": len(checked) + sum(counts),
                    "preflight": checked,
                }
                save(directory / "result.json", result)
                results.append(result)
                print(f"verified {variant} w{workers}: {result['responses']} responses", flush=True)
            finally:
                stop(child)
    save(
        args.output / "summary.json",
        {
            "status": "ok",
            "responses": sum(item["responses"] for item in results),
            "results": results,
        },
    )


if __name__ == "__main__":
    main()
