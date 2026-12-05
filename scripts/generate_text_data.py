#!/usr/bin/env python3
"""Generate Scoop's embedded Unicode tables from the fixed local UCD."""

import argparse
from pathlib import Path

from text_data.unicode import generate_unicode

ROOT = Path(__file__).resolve().parent.parent


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sysroot", type=Path, default=ROOT / "sysroot")
    parser.add_argument("--ucd-dir", type=Path)
    args = parser.parse_args()
    source = args.ucd_dir or args.sysroot / "vendor/text_backend/unicode"
    destination = args.sysroot / "src/scoop.text.backend/src/data"
    generate_unicode(source, destination)


if __name__ == "__main__":
    main()
