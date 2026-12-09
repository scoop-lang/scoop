"""Shared paths, input selection and publication for release components."""

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
import tomllib
from contextlib import contextmanager
from pathlib import Path

from build_support import RELEASE_CONFIG, ROOT
from download_support import download_directory
from target_catalog import current_host


def parser(description, *, version=True):
    result = argparse.ArgumentParser(description=description)
    if version:
        result.add_argument("--version")
    result.add_argument("--revision")
    result.add_argument("--work-dir", type=Path)
    result.add_argument("--output-dir", type=Path, default=ROOT / "tmp/dist")
    result.add_argument("--download-dir", type=Path)
    result.add_argument("--jobs", type=int, default=min(os.cpu_count() or 1, 6))
    return result


def workspace_version():
    with (ROOT / "Cargo.toml").open("rb") as cargo:
        return tomllib.load(cargo)["workspace"]["package"]["version"]


def configure(args, *, host_required=False):
    release = tomllib.loads(RELEASE_CONFIG.read_text(encoding="utf-8"))
    args.version = args.version or workspace_version()
    if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._+-]*", args.version):
        raise ValueError("--version must be usable as an archive name")
    if args.revision is None:
        args.revision = subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True
        ).strip()
        if subprocess.check_output(["git", "status", "--porcelain"], cwd=ROOT):
            args.revision += "+modified"
    if not args.revision or len(args.revision.splitlines()) != 1 or args.jobs < 1:
        raise ValueError("a single-line revision and positive --jobs are required")
    host = current_host()
    if host_required and host is None:
        raise ValueError("the selected operation requires a supported build host")
    args.host = host["rust_target"] if host else None
    args.work_dir = (args.work_dir or ROOT / "tmp/package").resolve()
    args.output_dir = args.output_dir.resolve()
    args.download_dir = download_directory(args.download_dir)
    return release


def host_work(args):
    return args.work_dir / "host" / args.host


def target_work(args, target):
    return args.work_dir / "targets" / target


def script(name, arguments, environment=None):
    subprocess.run(
        [sys.executable, ROOT / "scripts" / name, *map(str, arguments)], env=environment, check=True
    )


@contextmanager
def stage_directory(destination):
    """Replace an owned directory after its complete successor is ready."""
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".stage-", dir=destination.parent) as temporary:
        staged = Path(temporary) / "new"
        staged.mkdir()
        yield staged
        previous = Path(temporary) / "previous"
        if destination.exists():
            destination.rename(previous)
        try:
            staged.rename(destination)
        except OSError:
            if previous.exists():
                previous.rename(destination)
            raise


def file_inputs(paths, ignore=None):
    """Record file metadata without reading source or archive contents."""
    items = []

    def visit(path):
        if path.is_symlink():
            items.append([str(path), os.readlink(path)])
        elif path.is_dir():
            names = sorted(os.listdir(path))
            omitted = ignore(path, names) if ignore else ()
            items.append([str(path)])
            for name in names:
                if name not in omitted:
                    visit(path / name)
        else:
            stat = path.stat()
            items.append([str(path), stat.st_size, stat.st_mtime_ns, stat.st_mode])

    for path in paths:
        visit(path)
    return items


def matches(path, inputs, outputs):
    return (
        all(output.exists() for output in outputs)
        and path.is_file()
        and json.loads(path.read_text(encoding="utf-8")) == inputs
    )


def save_inputs(path, inputs):
    staged = path.with_suffix(".new")
    staged.write_text(json.dumps(inputs, separators=(",", ":")), encoding="utf-8")
    staged.replace(path)
