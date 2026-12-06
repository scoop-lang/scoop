"""Build all HTTP servers before running any timed load."""

import argparse
import hashlib
import json
import platform
import shutil
import subprocess
import time
import tomllib
from pathlib import Path

from common import REPO, ROOT, environment, save


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--scoop", type=Path, default=Path.home() / ".scoop/bin/scoop")
    args = parser.parse_args()
    work = args.work.resolve()
    (work / "bin").mkdir(parents=True, exist_ok=True)
    (work / "logs").mkdir(exist_ok=True)
    if (work / "build.json").exists():
        raise FileExistsError("use a new work directory for a new build")
    env = environment()
    env["CARGO_TARGET_DIR"] = str(work / "rust-target")
    commands = []

    def run(label, command, cwd=REPO):
        print(label, flush=True)
        started = time.monotonic()
        with (work / "logs" / f"{label}.log").open("w") as output:
            result = subprocess.run(
                command, cwd=cwd, env=env, stdout=output, stderr=subprocess.STDOUT
            )
        commands.append(
            {
                "label": label,
                "command": list(map(str, command)),
                "cwd": str(cwd),
                "seconds": time.monotonic() - started,
                "returncode": result.returncode,
            }
        )
        save(work / "build-commands.json", commands)
        if result.returncode:
            raise RuntimeError((work / "logs" / f"{label}.log").read_text())

    run("scoop-format", [args.scoop, "fmt", "--check", ROOT / "scoop/server.scoop"])
    run(
        "scoop-check",
        [
            args.scoop,
            "check",
            ROOT / "scoop/server.scoop",
            "--release",
            "--cache-dir",
            work / "scoop-cache",
        ],
    )
    run("go-download", ["go", "mod", "download"], ROOT / "go")
    run("go-vet", ["go", "vet", "./..."], ROOT / "go")
    run(
        "rust-format",
        ["cargo", "fmt", "--manifest-path", ROOT / "axum/Cargo.toml", "--", "--check"],
    )
    run(
        "rust-clippy",
        [
            "cargo",
            "clippy",
            "--manifest-path",
            ROOT / "axum/Cargo.toml",
            "--release",
            "--locked",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
    )
    run(
        "scoop-build",
        [
            args.scoop,
            "build",
            ROOT / "scoop/server.scoop",
            "--release",
            "--cache-dir",
            work / "scoop-cache",
            "--target-dir",
            work / "scoop-target",
            "-o",
            work / "bin/scoop",
        ],
    )
    for variant in ("nethttp", "gin"):
        run(
            f"go-{variant}",
            ["go", "build", "-trimpath", "-o", work / "bin" / variant, "./" + variant],
            ROOT / "go",
        )
    run(
        "rust-build",
        ["cargo", "build", "--manifest-path", ROOT / "axum/Cargo.toml", "--release", "--locked"],
    )
    shutil.copy2(work / "rust-target/release/scoop-http-benchmark-axum", work / "bin/axum")

    def capture(command, cwd=REPO):
        return subprocess.run(
            command,
            cwd=cwd,
            env=env,
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            check=False,
        ).stdout.strip()

    locks = tomllib.loads((ROOT / "axum/Cargo.lock").read_text())
    sources = {}
    for pattern in (
        "*.py",
        "*.lua",
        "scoop/*.scoop",
        "go/**/*.go",
        "go/go.mod",
        "go/go.sum",
        "axum/src/*.rs",
        "axum/Cargo.toml",
        "axum/Cargo.lock",
    ):
        for path in ROOT.glob(pattern):
            sources[str(path.relative_to(REPO))] = hashlib.sha256(path.read_bytes()).hexdigest()
    binaries = {name: str(work / "bin" / name) for name in ("scoop", "nethttp", "gin", "axum")}
    metadata = {
        "platform": platform.platform(),
        "architecture": platform.machine(),
        "cpu": capture(["sysctl", "-n", "machdep.cpu.brand_string"]),
        "cpu_topology": capture(
            ["sysctl", "hw.ncpu", "hw.perflevel0.physicalcpu", "hw.perflevel1.physicalcpu"]
        ),
        "memory_bytes": capture(["sysctl", "-n", "hw.memsize"]),
        "os": capture(["sw_vers"]),
        "cpu_affinity": "none",
        "versions": {
            "scoop": capture([args.scoop, "--version"]),
            "go": capture(["go", "version"]),
            "rust": capture(["rustc", "--version"]),
            "wrk": capture(["wrk", "-v"]).splitlines()[0],
            "oha": capture(["oha", "--version"]),
        },
        "go_modules": capture(["go", "list", "-m", "all"], ROOT / "go").splitlines(),
        "rust_packages": {item["name"]: item["version"] for item in locks["package"]},
        "binaries": binaries,
        "binary_bytes": {key: Path(value).stat().st_size for key, value in binaries.items()},
        "source_sha256": sources,
        "commands": commands,
    }
    save(work / "build.json", metadata)
    print(json.dumps(metadata["versions"], indent=2), flush=True)


if __name__ == "__main__":
    main()
