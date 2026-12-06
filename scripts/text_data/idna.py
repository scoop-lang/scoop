"""Generate the Unicode 18 UTS #46 profile and applicable conformance records."""

import re
import struct
from pathlib import Path

from .literals import byte_pages
from .unicode import scalars

STATUSES = {"valid": 0, "mapped": 1, "ignored": 2, "deviation": 3, "disallowed": 4}


def escaped_column(text: str) -> str | None:
    if text == '""':
        return ""
    value = re.sub(
        r"\\u([0-9a-fA-F]{4})|\\x\{([0-9a-fA-F]+)\}",
        lambda match: chr(int(match[1] or match[2], 16)),
        text,
    )
    result = []
    index = 0
    while index < len(value):
        code = ord(value[index])
        if 0xD800 <= code <= 0xDBFF:
            index += 1
            if index == len(value) or not 0xDC00 <= ord(value[index]) <= 0xDFFF:
                return None
            code = 0x10000 + (code - 0xD800) * 1024 + ord(value[index]) - 0xDC00
        elif 0xDC00 <= code <= 0xDFFF:
            return None
        result.append(chr(code))
        index += 1
    return "".join(result)


def conformance_records(path: Path):
    records = []
    skipped = 0
    for line in path.read_text().split("\n"):
        fields = [part.strip() for part in line.split("#", 1)[0].split(";")]
        if len(fields) < 5:
            continue
        source = escaped_column(fields[0])
        if source is None:
            skipped += 1
            continue
        unicode = escaped_column(fields[1]) if fields[1] else source
        ascii = escaped_column(fields[3]) if fields[3] else unicode
        status = fields[4] or fields[2] or "[]"
        statuses = {value.strip() for value in status.strip("[]").split(",") if value.strip()}
        # This library allows a terminal root label. Remove only DNS errors whose
        # sole cause is that empty terminal label; all other profile checks stay.
        if ascii is not None and ascii.isascii() and ascii.endswith("."):
            labels = ascii[:-1].split(".")
            if (
                all(0 < len(label) <= 63 for label in labels)
                and 1 + sum(1 + len(label) for label in labels) <= 255
            ):
                statuses.difference_update(("A4_1", "A4_2"))
        invalid = bool(statuses)
        if source in (".", "。", "．", "｡"):
            ascii = unicode = "."
            invalid = False
        if not invalid and (ascii is None or unicode is None):
            raise ValueError("valid IDNA vector has an ill-formed expected output")
        values = (source, "" if invalid else ascii, "" if invalid else unicode)
        records.append(
            ";".join(" ".join(f"{ord(character):X}" for character in value) for value in values)
            + f";{int(invalid)}"
        )
    return records, skipped


def generate_idna(source: Path, ucd: Path, cone: Path):
    path = source / "IdnaMappingTable.txt"
    text = path.read_text()
    if "# Version: 18.0.0" not in text:
        raise ValueError("UTS #46 mapping data is not Unicode 18")
    values = [4] * 0x110000
    mappings = {}
    records = bytearray()
    pool = bytearray()
    previous = -1
    for line in text.split("\n"):
        fields = [part.strip() for part in line.split("#", 1)[0].split(";")]
        if len(fields) < 2:
            continue
        bounds = [int(part, 16) for part in fields[0].split("..")]
        start, end = bounds[0], bounds[-1]
        if start <= previous or start > end or end >= 0x110000:
            raise ValueError("invalid UTS #46 mapping range")
        previous = end
        value = STATUSES[fields[1]]
        if value == 1:
            sequence = scalars(fields[2])
            if not sequence:
                raise ValueError("empty mapped sequence")
            if sequence not in mappings:
                mappings[sequence] = len(mappings) + 1
                records.extend(struct.pack("<II", len(pool) // 4, len(sequence)))
                pool.extend(struct.pack(f"<{len(sequence)}I", *sequence))
            value |= mappings[sequence] << 4
        values[start : end + 1] = [value] * (end - start + 1)
    for line in (ucd / "UnicodeData.txt").read_text().splitlines():
        fields = line.split(";")
        if fields[2].startswith("M"):
            if fields[1].endswith(("First>", "Last>")):
                raise ValueError("unexpected mark range in fixed UnicodeData")
            values[int(fields[0], 16)] |= 8
    destination = cone / "src/data"
    destination.mkdir(parents=True, exist_ok=True)
    (destination / "uts46-properties.bin").write_bytes(
        byte_pages(struct.pack(f"<{len(values)}I", *values), 4)
    )
    (destination / "uts46-mappings.bin").write_bytes(records)
    (destination / "uts46-scalars.bin").write_bytes(pool)
    tests = cone / "tests/data"
    tests.mkdir(parents=True, exist_ok=True)
    corpus, skipped = conformance_records(source / "IdnaTestV2.txt")
    (tests / "idna-profile.txt").write_text("\n".join(corpus) + "\n")
    print(
        f"UTS #46: {len(mappings)} mappings; {len(corpus)} profile vectors, {skipped} ill-formed source vectors skipped"
    )
