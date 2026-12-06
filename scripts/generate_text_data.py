#!/usr/bin/env python3
"""Generate Scoop's text tables from the selected local standard inputs."""

import argparse
from pathlib import Path

from text_data.encoding import generate_encoding
from text_data.idna import generate_idna
from text_data.segmenter import generate_segmenter
from text_data.unicode import generate_unicode
from text_data.width import generate_width

ROOT = Path(__file__).resolve().parent.parent


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sysroot", type=Path, default=ROOT / "sysroot")
    parser.add_argument("--ucd-dir", type=Path)
    parser.add_argument(
        "--component",
        choices=("unicode", "encoding", "segmenter", "width", "idna", "all"),
        default="all",
    )
    args = parser.parse_args()
    source = args.ucd_dir or args.sysroot / "vendor/text_backend/unicode"
    destination = args.sysroot / "src/scoop.text.backend/src/data"
    if args.component in ("unicode", "all"):
        generate_unicode(source, destination)
    if args.component in ("encoding", "all"):
        generate_encoding(
            args.sysroot / "vendor/text_backend/encoding", args.sysroot / "src/scoop.charset"
        )
    if args.component in ("segmenter", "all"):
        generate_segmenter(
            args.sysroot / "vendor/text_backend/segmenter/data/data",
            args.sysroot / "src/scoop.charset",
        )
    if args.component in ("width", "all"):
        generate_width(
            args.sysroot / "vendor/text_backend/width", source, args.sysroot / "src/scoop.charset"
        )
    if args.component in ("idna", "all"):
        generate_idna(
            args.sysroot / "vendor/text_backend/idna", source, args.sysroot / "src/scoop.idna"
        )


if __name__ == "__main__":
    main()
