"""Run published examples, using files returned by scoop example."""

import argparse
import json
import os
import platform
import subprocess
import sys
from pathlib import Path

from process_examples import (
    environment_variables,
    file_report,
    http_client,
    processes,
    run,
    terminal_output,
)

EXPECTED = {
    "start/hello": "Hello, Scoop!\n",
    "start/single-file": '{"name":"Ada","scores":[7,9]}\nAda: 9\nno note\n',
    "start/cone": "Hello, Ada!\nHello, Lin!\n",
    "language/overview": "point=(3, 4)\nx=3\npoint missing\nAda\nguest\n3\n",
    "language/option": "Hello, Ada!\nHello, guest!\n3\n84\npresent, scalars=0\nfallback\n",
    "language/struct": "original=(3, 4)\nmoved=(8, 4)\ntrue\n",
    "language/enum": "Found: Ada\nNo matching name\n",
    "language/functions": "Hello, Scoop!\nHi, Ada.\nHello, Lin!\nHello, Lin!\n",
    "language/lambdas": "6\n0\n7\ncalls=1\n",
    "language/interfaces": "Ada\nScoop\n",
    "language/generics": "42\nScoop\nHello, Ada!\nHello, Scoop!\n",
    "language/visibility": "Hello, Ada!\n",
    "language/companion": "origin=(0, 0)\ndiagonal=(3, 3)\n",
    "language/errors": "count=3\nfinished\ncount must be positive\nfinished\nresult=8\ninvalid: not an integer\n",
    "language/compiler-inputs": (
        "version=1.2.3\nHello, Scoop!\nbytes=14, first=72\n"
        "file=banner.txt\nfile=docs/help.txt\nhelp bytes=12\nprivate bytes=0\n"
    ),
    "language/swift-bridge": "true\ntrue\n",
    "language/imports": (
        "Hello, Ada!\nGood day, Ada.\nHello, Lin!\nGood day, Lin.\nHello, Lin!\nGood day, Grace.\n"
    ),
    "text/strings": "Hello, Ada!\n${name}\nscalars=2, bytes=4\nA|中|\nabcdefghijklmnopqrstuvwxyz\n",
    "collections/list": "snapshot: Ada\nsnapshot: Lin\ncurrent first: Grace\nsizes=2,3\n",
    "collections/map": "red=2\nblue=1\nmissing=0\n",
    "io/resources": "stop writing\nclosed=true\nsaved before failure\ntemporary directory removed\n",
    "io/unix-files": "true\ntrue\ntrue\n",
    "io/files": "Hello, Scoop!\nSecond line\nbytes=26\nnotes.txt\n",
    "json/typed": '{"name":"Ada","scores":[7,9]}\nAda: 9\nno note\n',
    "async/tasks": "42\nCancelled task cleaned up\n",
    "http/get": "200\nHello, Scoop!\n",
    "http/existing-connection": "200\nHello, borrowed connection!\n",
    "cli/options": "Hello, Ada!\nHello, Ada!\n",
    "test/assertions": None,
    "io/processes": "stdout: Hello, 子进程!\nstderr: child diagnostic\nexit 0\nempty: 0 bytes, exit 0\nfailed: exit 7, child failed\ntimeout: partial output\nspawn failed before a child was created\n",
    "io/environment": None,
    "terminal/output": "Scoop text report\nbytes=18, scalars=7, graphemes=4\n",
    "apps/file-report": "lines=2, scalars=4, utf8Bytes=6\n",
    "ui/state": None,
    "ui/atlas": "0 ms -> 0\n80 ms -> 1\n200 ms -> 1\n240 ms -> 2\n320 ms -> 0\n",
    "audio/battle-city": "Battle City: two shots, two blasts, 122880 music frames consumed.\n",
    "markdown/source": "# Notes\n---\n# Updated notes\n\nA paragraph with **source formatting**.\n\n",
}


def cli_example(command, directory, environment, logs):
    executable = directory / ("greet-example.exe" if os.name == "nt" else "greet-example")
    run(
        command + ["build", "--release", "greet.scoop", "-o", str(executable)],
        directory,
        environment,
        logs / "build.log",
    )
    # Observe the application's streams separately from compiler progress and diagnostics.
    result = run(
        [str(executable), "Ada", "--count", "2", "--excited"],
        directory,
        environment,
        logs / "run.log",
    )
    assert not result.stderr, f"cli/options: unexpected stderr {result.stderr!r}"
    help_text = run([str(executable), "--help"], directory, environment, logs / "help.log")
    assert all(name in help_text.stdout for name in ("Name to greet", "--count", "--excited"))
    assert not help_text.stderr, f"cli/options: help wrote stderr {help_text.stderr!r}"
    invalid = run(
        [str(executable), "Ada", "--count", "0"], directory, environment, logs / "invalid.log", 2
    )
    assert not invalid.stdout, f"cli/options: invalid input wrote stdout {invalid.stdout!r}"
    assert invalid.stderr == "count must be positive\n"
    decoding = run(
        [str(executable), "Ada", "--count", "invalid"],
        directory,
        environment,
        logs / "decoding.log",
        2,
    )
    assert not decoding.stdout, f"cli/options: decoding failure wrote stdout {decoding.stdout!r}"
    assert decoding.stderr, "cli/options: decoding failure did not explain the error"
    return result


def validate(topic, command, work, environment):
    id = topic["id"]
    directory = work / "programs" / id
    logs = work / "logs" / id
    logs.mkdir(parents=True, exist_ok=True)
    for file in topic["files"]:
        path = directory / file["path"]
        path.parent.mkdir(parents=True, exist_ok=True)
        if not path.exists() or path.read_text() != file["text"]:
            path.write_text(file["text"])
    temporary = directory / "temporary"
    temporary.mkdir(exist_ok=True)
    environment = {**environment, "TMPDIR": str(temporary) + "/"}
    if id == "http/get":
        stdout = http_client(command, directory, environment, logs).stdout
    elif id == "cli/options":
        stdout = cli_example(command, directory, environment, logs).stdout
    elif id == "io/processes":
        stdout = processes(command, directory, environment, logs)
    elif id == "io/environment":
        environment_variables(command, directory, environment, logs)
        return
    elif id == "terminal/output":
        stdout = terminal_output(command, directory, environment, logs)
    elif id == "apps/file-report":
        stdout = file_report(command, directory, environment, logs)
    elif id == "ui/state":
        run(command + ["test", "--release", "."], directory, environment, logs / "test.log")
        run(command + ["build", "--release", "."], directory, environment, logs / "build.log")
        return
    elif id == "language/compiler-inputs":
        executable = directory / "embedded-example"
        for label, value in (("present", "1.2.3"), ("missing", None), ("empty", "")):
            build_environment = environment.copy()
            if value is None:
                build_environment.pop("SCOOP_EXAMPLE_VERSION", None)
            else:
                build_environment["SCOOP_EXAMPLE_VERSION"] = value
            run(
                command + ["build", "--release", ".", "-o", str(executable)],
                directory,
                build_environment,
                logs / f"{label}-build.log",
            )
            stdout = run(
                [str(executable)],
                directory,
                {**environment, "SCOOP_EXAMPLE_VERSION": "runtime"},
                logs / f"{label}-run.log",
            ).stdout
            version = "dev" if value is None else value
            expected = EXPECTED[id].replace("version=1.2.3\n", f"version={version}\n", 1)
            assert stdout == expected, f"{id} ({label}): unexpected stdout {stdout!r}"
        return
    elif id == "test/assertions":
        run(command + ["test", "--release", "."], directory, environment, logs / "test.log")
        listing = run(
            command + ["test", "--release", "--list", "."],
            directory,
            environment,
            logs / "list.log",
        ).stdout
        assert "division returns a value" in listing and "zero count reports the reason" in listing
        filtered = run(
            command + ["test", "--release", "--filter", "zero count", "."],
            directory,
            environment,
            logs / "filter.log",
        ).stdout
        assert "zero count reports the reason" in filtered
        assert "division returns a value" not in filtered
        return
    else:
        if id == "language/visibility":
            directory = directory / "app"
            run(command + ["test", "--release", "."], directory, environment, logs / "test.log")
            source = "."
        elif id in ("start/cone", "language/imports", "language/swift-bridge"):
            source = "."
        else:
            source = topic["files"][0]["path"]
        stdout = run(
            command + ["run", "--release", source], directory, environment, logs / "run.log"
        ).stdout
    assert stdout == EXPECTED[id], f"{id}: unexpected stdout {stdout!r}"
    if id == "start/hello":
        run(command + ["check", "main.scoop"], directory, environment, logs / "check.log")
    if id.startswith("io/"):
        assert not list(temporary.glob("scoop-*")), "Example leaked its temporary directory"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scoop", type=Path, required=True)
    parser.add_argument("--sysroot", type=Path, required=True)
    parser.add_argument("--work-dir", type=Path, required=True)
    parser.add_argument("--topics", nargs="+")
    args = parser.parse_args()
    work = args.work_dir.resolve()
    work.mkdir(parents=True, exist_ok=True)
    # Multicall launchers select Scoop by argv[0], so preserve the executable alias.
    command = [str(args.scoop.absolute()), "--sysroot", str(args.sysroot.resolve())]
    environment = os.environ.copy()
    # All examples consume one installation and share its ordinary Cone cache.
    environment["SCOOP_CACHE_DIR"] = str(work / "cache")
    index = json.loads(
        run(
            command + ["example", "--list", "--format", "json"],
            work,
            environment,
            work / "index.log",
        ).stdout
    )
    ids = [topic["id"] for topic in index["topics"]]
    assert set(ids) == set(EXPECTED), "Update the explicit example checks when publishing topics"
    if args.topics:
        assert set(args.topics) <= set(ids), "Unknown topic selection"
        ids = args.topics
    failures = []
    skipped = 0
    for id in ids:
        if id == "io/unix-files" and sys.platform not in {"linux", "darwin"}:
            print(f"SKIP {id}: requires macOS or Linux", flush=True)
            skipped += 1
            continue
        if id == "language/swift-bridge" and sys.platform != "darwin":
            print(f"SKIP {id}: requires macOS and Swift", flush=True)
            skipped += 1
            continue
        if id == "audio/battle-city" and not (
            sys.platform in {"darwin", "win32"}
            or (sys.platform == "linux" and platform.libc_ver()[0] == "glibc")
        ):
            print(f"SKIP {id}: requires macOS, GNU/Linux or Windows audio output", flush=True)
            skipped += 1
            continue
        try:
            topic = json.loads(
                run(
                    command + ["example", id, "--format", "json"],
                    work,
                    environment,
                    work / "topic.log",
                ).stdout
            )
            validate(topic, command, work, environment)
            print(f"PASS {id}", flush=True)
        except (AssertionError, OSError, subprocess.SubprocessError) as error:
            failures.append(id)
            print(f"FAIL {id}: {error}", flush=True)
    print(
        f"{len(ids) - len(failures) - skipped}/{len(ids) - skipped} topics passed; {skipped} skipped; logs: {work / 'logs'}"
    )
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
