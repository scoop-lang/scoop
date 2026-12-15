#!/usr/bin/env python3
"""Check out the exact base and UI library revisions used by this Scoop checkout."""

import argparse
import subprocess
import tomllib
from pathlib import Path

from library_sources import LIBRARY_VERSIONS


def checkout(destination, repository, revision, local):
    def git(*args, **kwargs):
        return subprocess.run(["git", "-C", destination, *args], **kwargs)

    if not (destination / ".git").exists():
        subprocess.run(["git", "init", "-q", "--object-format=sha256", destination], check=True)
        git("remote", "add", "origin", repository, check=True)
    head = git("rev-parse", "--verify", "--quiet", "HEAD", capture_output=True, text=True)
    if head.stdout.strip() == revision:
        return
    if git(
        "rev-parse", "--verify", "--quiet", revision + "^{commit}", capture_output=True
    ).returncode:
        source = local / Path(repository).stem if local else repository
        git("fetch", "--depth=1", source, revision, check=True)
    git("checkout", "--detach", revision, check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--local", type=Path, help="Fetch from sibling clones in this directory")
    parser.add_argument("--only", help="Check out only the named library workspace")
    args = parser.parse_args()
    with LIBRARY_VERSIONS.open("rb") as handle:
        libraries = tomllib.load(handle)
    if args.only:
        if args.only not in libraries:
            parser.error(f"unknown workspace: {args.only}")
        libraries = {args.only: libraries[args.only]}
    for name, library in libraries.items():
        checkout(
            LIBRARY_VERSIONS.parent / name,
            library["repository"],
            library["revision"],
            args.local.resolve() if args.local else None,
        )


if __name__ == "__main__":
    main()
