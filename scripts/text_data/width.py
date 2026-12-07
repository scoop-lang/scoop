"""Convert unicode-width 0.2.3 tables and its literal regression vectors."""

import re
from pathlib import Path

from .literals import STRING_LITERAL, byte_pages, numeric_tables, rust_string


def packed_width(tables, code: int, wide: bool) -> int:
    root = tables["WIDTH_ROOT_CJK" if wide else "WIDTH_ROOT"]
    middle = tables["WIDTH_MIDDLE"][root[code >> 13]][(code >> 7) & 63]
    packed = tables["WIDTH_LEAVES"][middle][(code >> 2) & 31]
    width = (packed >> (2 * (code & 3))) & 3
    if width != 3:
        return width
    if code == 0x17D8:
        return 3
    if code in ((0x338, 0xFE00, 0xFE01, 0xFE02, 0xFE0F) if wide else (0xFE01, 0xFE0E, 0xFE0F)):
        return 0
    if (
        code in (10, 0x5DC, 0x1A10, 0x10C03, 0x16D67, 0x16D68)
        or 0x622 <= code <= 0x882
        or 0x1780 <= code <= 0x17AF
        or 0x2D31 <= code <= 0x2D6F
        or 0xA4FC <= code <= 0xA4FD
        or 0x1F1E6 <= code <= 0x1F1FF
    ):
        return 1
    return 2


def apply_ranges(flags: bytearray, ranges, bit: int):
    for start, end in ranges:
        flags[start : end + 1] = bytes(value | bit for value in flags[start : end + 1])


def auxiliary_flags(tables, ucd: Path) -> bytes:
    flags = bytearray(0x110000)
    for leaf, high in enumerate((0, 8, 9, 10, 12, 0x7C, 0x7D)):
        for low in range(1024):
            if (tables["EMOJI_PRESENTATION_LEAVES"][leaf][low >> 3] >> (low & 7)) & 1:
                flags[(high << 10) + low] |= 1
    for prefix, highs, bit in (
        ("TEXT_PRESENTATION", (0x23, 0x25, 0x26, 0x27, 0x2B, 0x1F0, 0x1F3, 0x1F4, 0x1F5, 0x1F6), 2),
        ("EMOJI_MODIFIER", (0x26, 0x27, 0x1F3, 0x1F4, 0x1F5, 0x1F6, 0x1F9, 0x1FA), 4),
    ):
        for leaf, high in enumerate(highs):
            apply_ranges(
                flags,
                [
                    ((high << 8) + low, (high << 8) + top)
                    for low, top in tables[f"{prefix}_LEAF_{leaf}"]
                ],
                bit,
            )
    apply_ranges(
        flags,
        [
            (0x34F, 0x34F),
            (0x17B4, 0x17B5),
            (0x180B, 0x180D),
            (0x180F, 0x180F),
            (0x200D, 0x200D),
            (0xFE00, 0xFE0F),
            (0xE0100, 0xE01EF),
        ],
        8,
    )
    apply_ranges(
        flags, [(0x644, 0x644), (0x6B5, 0x6B8), (0x76A, 0x76A), (0x8A6, 0x8A6), (0x8C7, 0x8C7)], 16
    )
    for code in range(0x110000):
        if flags[code] & 8:
            flags[code] |= 32
        if packed_width(tables, code, False) == 0:
            flags[code] |= 64
    for name, bit, clear in (
        ("SOLIDUS_TRANSPARENT", 32, False),
        ("NON_TRANSPARENT_ZERO_WIDTHS", 64, True),
    ):
        ranges = [
            (int.from_bytes(bytes(low), "little"), int.from_bytes(bytes(high), "little"))
            for low, high in tables[name]
        ]
        if clear:
            for low, high in ranges:
                for code in range(low, high + 1):
                    flags[code] &= ~bit
        else:
            apply_ranges(flags, ranges, bit)
    for line in (ucd / "EastAsianWidth.txt").read_text().splitlines():
        fields = line.split("#", 1)[0].split(";")
        if len(fields) != 2 or fields[1].strip() != "A":
            continue
        bounds = [int(word, 16) for word in fields[0].strip().split("..")]
        for code in range(bounds[0], bounds[-1] + 1):
            if packed_width(tables, code, True) == 1:
                flags[code] |= 128
    return bytes(flags)


def width_vectors(source: Path, destination: Path, flags: bytes):
    text = (source / "tests/tests.rs").read_text()
    pattern = r"assert_width!\(\s*(" + STRING_LITERAL + r"),\s*(\d+),\s*(\d+)\s*,?\s*\)"
    vectors = []
    for literal, narrow, wide in re.findall(pattern, text):
        value = rust_string(literal)
        if any(ord(character) < 32 or 0x7F <= ord(character) < 0xA0 for character in value):
            narrow = wide = -1
        else:
            wide = int(wide) + sum(bool(flags[ord(character)] & 128) for character in value)
        vectors.append(f"{narrow};{wide};" + " ".join(f"{ord(character):X}" for character in value))
    if len(vectors) < 150:
        raise ValueError("upstream literal width vectors changed format")
    destination.write_text("\n".join(vectors) + "\n")


def generate_width(source: Path, ucd: Path, cone: Path):
    text = (source / "src/gen/tables.rs").read_text()
    if not re.search(r"UNICODE_VERSION:[^=]+?= \(18, 0, 0\)", text):
        raise ValueError("unicode-width tables do not use Unicode 18")
    tables = numeric_tables(text)
    destination = cone / "src/data/width"
    destination.mkdir(parents=True, exist_ok=True)
    blob = bytearray()
    offsets = []
    for name in ("WIDTH_ROOT", "WIDTH_ROOT_CJK", "WIDTH_MIDDLE", "WIDTH_LEAVES"):
        values = tables[name]
        data = (
            bytes(values) if isinstance(values[0], int) else b"".join(bytes(row) for row in values)
        )
        offsets.append((name + "_OFFSET", len(blob)))
        blob.extend(data)
    flags = auxiliary_flags(tables, ucd)
    offsets.append(("WIDTH_PROPERTIES_OFFSET", len(blob)))
    blob.extend(byte_pages(flags))
    (destination / "tables.bin").write_bytes(blob)
    offset_lines = [
        "// Generated logical byte offsets into the fixed width table.",
        "package scoop.charset",
        "",
    ]
    for name, offset in offsets:
        offset_lines.extend([f"internal const val {name}: Long = {offset}L", ""])
    (cone / "src/width/offsets.scoop").write_text("\n".join(offset_lines))
    constants = re.findall(
        r"const (\w+): Self = Self\((0b[01]+|0)\);", (source / "src/gen/width_info.rs").read_text()
    )
    if len(constants) != 43:
        raise ValueError("unexpected unicode-width state constants")
    lines = [
        "// Generated from unicode-width 0.2.3; see the retained MIT/Apache notices.",
        "package scoop.charset",
        "",
        "internal struct WidthInfo(val bits: Int) {",
        "    companion object {",
    ]
    lines.extend(f"        const val {name}: Int = {int(value, 0)}" for name, value in constants)
    lines.extend(["    }", "}", ""])
    (cone / "src/width/info.scoop").write_text("\n".join(lines))
    width_vectors(source, cone / "tests/data/width-vectors.txt", flags)
