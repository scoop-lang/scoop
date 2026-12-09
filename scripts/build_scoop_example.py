"""Build and install the standalone example reader without building the compiler."""

import argparse
import os
import shutil
import tomllib
from pathlib import Path

from build_external_command import build
from build_external_command import install as install_binary
from build_support import ROOT


def example_sources():
    sysroot = ROOT / "sysroot"
    with (sysroot / "share/scoop/examples/catalog.toml").open("rb") as stream:
        topics = tomllib.load(stream)["topics"]
    return sorted(
        {
            sysroot / entry["source"]
            for topic in topics
            for entry in topic.get("files", ())
            if not entry["source"].startswith("share/scoop/examples/")
        }
    )


def stage_examples(root):
    sysroot = ROOT / "sysroot"
    source_dir = sysroot / "share/scoop/examples"
    examples = root / "share/scoop/examples"
    if examples.resolve() == source_dir.resolve():
        return
    shutil.copytree(source_dir, examples, dirs_exist_ok=True)
    catalog = examples / "catalog.toml"
    text = catalog.read_text(encoding="utf-8")
    for source in example_sources():
        relative = source.relative_to(sysroot)
        dest = examples / "library" / relative
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, dest)
        text = text.replace(
            f'source = "{relative.as_posix()}"', f'source = "{dest.relative_to(root).as_posix()}"'
        )
    catalog.write_text(text, encoding="utf-8")


def install(binary, sysroot):
    install_binary(binary, sysroot)
    stage_examples(sysroot)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sysroot", type=Path, default=ROOT / "sysroot")
    parser.add_argument(
        "--target-dir",
        type=Path,
        default=ROOT.parent / "scoop-work/scoop-example/cargo",
    )
    args = parser.parse_args()
    binary = build("scoop-example", args.target_dir.resolve(), os.environ.copy())
    install(binary, args.sysroot.resolve())
    print(f"Installed {args.sysroot.resolve() / 'libexec/scoop/commands' / binary.name}")


if __name__ == "__main__":
    main()
