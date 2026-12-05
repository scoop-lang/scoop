"""Convert Unicode 18 UCD records to the private Scoop table layouts."""

import re
import struct
from array import array
from pathlib import Path

VERSION = "18.0.0"
LIMIT = 0x110000
BIDI = [
    "L",
    "R",
    "AL",
    "EN",
    "ES",
    "ET",
    "AN",
    "CS",
    "NSM",
    "BN",
    "B",
    "S",
    "WS",
    "ON",
    "LRE",
    "LRO",
    "RLE",
    "RLO",
    "PDF",
    "LRI",
    "RLI",
    "FSI",
    "PDI",
]
BIDI_NAMES = [
    "Left_To_Right",
    "Right_To_Left",
    "Arabic_Letter",
    "European_Number",
    "European_Separator",
    "European_Terminator",
    "Arabic_Number",
    "Common_Separator",
    "Nonspacing_Mark",
    "Boundary_Neutral",
    "Paragraph_Separator",
    "Segment_Separator",
    "White_Space",
    "Other_Neutral",
    "Left_To_Right_Embedding",
    "Left_To_Right_Override",
    "Right_To_Left_Embedding",
    "Right_To_Left_Override",
    "Pop_Directional_Format",
    "Left_To_Right_Isolate",
    "Right_To_Left_Isolate",
    "First_Strong_Isolate",
    "Pop_Directional_Isolate",
]
JOINING = ["U", "C", "D", "L", "R", "T"]
JOINING_NAMES = [
    "Non_Joining",
    "Join_Causing",
    "Dual_Joining",
    "Left_Joining",
    "Right_Joining",
    "Transparent",
]


def code_range(text):
    parts = text.strip().split("..")
    start = int(parts[0], 16)
    end = int(parts[-1], 16)
    if not 0 <= start <= end < LIMIT:
        raise ValueError(f"invalid code point range {text}")
    return start, end + 1


def scalars(text):
    result = tuple(int(part, 16) for part in text.split())
    if any(not 0 <= value < LIMIT or 0xD800 <= value <= 0xDFFF for value in result):
        raise ValueError(f"invalid scalar sequence {text}")
    return result


def property_records(path, *, missing=False):
    for line in path.read_text(encoding="utf-8").splitlines():
        if missing:
            match = re.match(r"\s*#\s*@missing:\s*([^;]+);\s*([^#;]+)", line)
            if match:
                yield (*code_range(match[1]), match[2].strip())
        else:
            content = line.split("#", 1)[0].strip()
            if content:
                fields = [field.strip() for field in content.split(";")]
                if len(fields) < 2:
                    raise ValueError(f"invalid property record in {path}: {line}")
                yield (*code_range(fields[0]), fields[1])


def unicode_records(path):
    properties = array("I", [0]) * LIMIT
    decompositions, lower, upper = {}, {}, {}
    pending = None
    for line in path.read_text(encoding="utf-8").splitlines():
        if not line:
            continue
        fields = line.split(";")
        if len(fields) != 15:
            raise ValueError(f"invalid UnicodeData record: {line}")
        code = int(fields[0], 16)
        if not 0 <= code < LIMIT:
            raise ValueError(f"invalid UnicodeData code point {fields[0]}")
        if fields[1].endswith(", First>"):
            if pending is not None:
                raise ValueError("nested UnicodeData range")
            pending = (code, fields)
            continue
        if fields[1].endswith(", Last>"):
            if pending is None or pending[0] > code:
                raise ValueError("unmatched UnicodeData range")
            start, first = pending
            pending = None
            if first[2:5] != fields[2:5]:
                raise ValueError("inconsistent UnicodeData range properties")
            category, combining = first[2], int(first[3])
        else:
            if pending is not None:
                raise ValueError("unterminated UnicodeData range")
            start, category, combining = code, fields[2], int(fields[3])
        if not 0 <= combining <= 255:
            raise ValueError("combining class does not fit its table field")
        value = combining | (0x200 if category == "Nd" else 0)
        if value:
            for point in range(start, code + 1):
                properties[point] = value
        if fields[5] and not fields[5].startswith("<"):
            decompositions[code] = scalars(fields[5])
        if fields[12]:
            upper[code] = scalars(fields[12])
        if fields[13]:
            lower[code] = scalars(fields[13])
    if pending is not None:
        raise ValueError("unterminated UnicodeData range")
    return properties, decompositions, lower, upper


def hangul(code):
    index = code - 0xAC00
    if not 0 <= index < 11172:
        return None
    result = (0x1100 + index // 588, 0x1161 + index % 588 // 28)
    trailing = index % 28
    return result + (0x11A7 + trailing,) if trailing else result


def flatten_decompositions(decompositions):
    cache, visiting = {}, set()

    def expand(code):
        if code in cache:
            return cache[code]
        if code in visiting:
            raise ValueError("cyclic canonical decomposition")
        syllable = hangul(code)
        if syllable is not None:
            return syllable
        if code not in decompositions:
            return (code,)
        visiting.add(code)
        result = tuple(part for child in decompositions[code] for part in expand(child))
        visiting.remove(code)
        cache[code] = result
        return result

    return {code: expand(code) for code in decompositions}


def apply_enum(properties, path, short_names, long_names, shift):
    values = {name: index for index, name in enumerate(short_names)}
    values.update({name: index for index, name in enumerate(long_names)})
    mask = 255 << shift
    for missing in (True, False):
        for start, end, name in property_records(path, missing=missing):
            if name not in values:
                raise ValueError(f"unknown property value {name} in {path}")
            value = values[name] << shift
            for code in range(start, end):
                properties[code] = (properties[code] & ~mask) | value


def pack_properties(properties):
    pages, indexes, unique = [], [], {}
    for start in range(0, LIMIT, 256):
        page = struct.pack("<256I", *properties[start : start + 256])
        if page not in unique:
            unique[page] = len(pages)
            pages.append(page)
        indexes.append(unique[page])
    if len(pages) > 65536:
        raise ValueError("Unicode property page index overflow")
    return struct.pack(f"<{len(indexes)}H", *indexes) + b"".join(pages)


def pack_mapping(mapping):
    records, pool, offsets = bytearray(), [], {}
    for code, sequence in sorted(mapping.items()):
        if sequence == (code,):
            continue
        if sequence not in offsets:
            offsets[sequence] = len(pool)
            pool.extend(sequence)
        records.extend(struct.pack("<III", code, offsets[sequence], len(sequence)))
    return bytes(records), struct.pack(f"<{len(pool)}I", *pool)


def composition_pairs(decompositions, exclusions):
    result = {}
    for code, sequence in decompositions.items():
        if code not in exclusions and len(sequence) == 2:
            if sequence in result:
                raise ValueError("duplicate canonical composition pair")
            result[sequence] = code
    return result


def apply_normalization_properties(properties, path):
    values = {"Y": 0, "N": 1, "M": 2}
    for line in path.read_text(encoding="utf-8").splitlines():
        content = line.split("#", 1)[0].strip()
        if not content:
            continue
        fields = [field.strip() for field in content.split(";")]
        if fields[1] != "NFC_QC":
            continue
        value = values[fields[2]] << 12
        start, end = code_range(fields[0])
        for code in range(start, end):
            properties[code] = (properties[code] & ~0x3000) | value


def generate_unicode(source: Path, output: Path):
    if VERSION not in (source / "ReadMe.txt").read_text(encoding="utf-8"):
        raise ValueError(f"expected Unicode {VERSION} UCD")
    properties, decompositions, lower, upper = unicode_records(source / "UnicodeData.txt")
    flags = {"Alphabetic": 0x100, "Cased": 0x400, "Case_Ignorable": 0x800}
    for start, end, name in property_records(source / "DerivedCoreProperties.txt"):
        if name in flags:
            for code in range(start, end):
                properties[code] |= flags[name]
    apply_enum(properties, source / "extracted/DerivedBidiClass.txt", BIDI, BIDI_NAMES, 16)
    apply_enum(properties, source / "extracted/DerivedJoiningType.txt", JOINING, JOINING_NAMES, 24)
    for line in (source / "SpecialCasing.txt").read_text(encoding="utf-8").splitlines():
        content = line.split("#", 1)[0].strip()
        if not content:
            continue
        fields = [field.strip() for field in content.split(";")]
        if len(fields) < 5:
            raise ValueError("invalid SpecialCasing record")
        if not fields[4]:
            code = int(fields[0], 16)
            lower[code], upper[code] = scalars(fields[1]), scalars(fields[3])
    folding = {}
    for line in (source / "CaseFolding.txt").read_text(encoding="utf-8").splitlines():
        content = line.split("#", 1)[0].strip()
        if not content:
            continue
        fields = [field.strip() for field in content.split(";")]
        if fields[1] in ("C", "F"):
            folding[int(fields[0], 16)] = scalars(fields[2])
    exclusions = set()
    for start, end, name in property_records(source / "DerivedNormalizationProps.txt"):
        if name == "Full_Composition_Exclusion":
            exclusions.update(range(start, end))
    pairs = composition_pairs(decompositions, exclusions)
    apply_normalization_properties(properties, source / "DerivedNormalizationProps.txt")
    for code in decompositions:
        properties[code] |= 0x4000
    for code, sequence in folding.items():
        if sequence != (code,):
            properties[code] |= 0x8000
    output.mkdir(parents=True, exist_ok=True)
    (output / "properties.bin").write_bytes(pack_properties(properties))
    for name, mapping in (
        ("decomposition", flatten_decompositions(decompositions)),
        ("lowercase", lower),
        ("uppercase", upper),
        ("casefold", folding),
    ):
        records, pool = pack_mapping(mapping)
        (output / f"{name}.records.bin").write_bytes(records)
        (output / f"{name}.values.bin").write_bytes(pool)
        print(f"{name}: {len(records) // 12} records, {len(pool) // 4} scalars", flush=True)
    (output / "composition.bin").write_bytes(
        b"".join(struct.pack("<III", *pair, code) for pair, code in sorted(pairs.items()))
    )
    print(f"Unicode {VERSION}: {len(pairs)} composition pairs", flush=True)
