"""Convert the selected WHATWG indexes to private Scoop codec tables."""

import json
import struct
from pathlib import Path

COMMIT = "7d2e3e08e11f57ba1b080390b490d53648c6f69c"
SINGLE_BYTE = [
    ("CP866", "ibm866"),
    *[(f"ISO-8859-{number}", f"iso-8859-{number}") for number in range(2, 9)],
    *[(f"ISO-8859-{number}", f"iso-8859-{number}") for number in (10, 13, 14, 15, 16)],
    ("KOI8-R", "koi8-r"),
    ("KOI8-U", "koi8-u"),
    ("MACROMAN", "macintosh"),
    ("CP874", "windows-874"),
    *[(f"CP{number}", f"windows-{number}") for number in range(1250, 1259)],
    ("MACCYRILLIC", "x-mac-cyrillic"),
]
BASE_ENCODINGS = [
    ("US-ASCII", "Ascii", ["ASCII", "ANSI_X3.4-1968", "ANSI_X3.4-1986"]),
    ("ISO-8859-1", "Latin1", ["ISO8859-1", "ISO_8859-1", "LATIN1", "L1", "CP819"]),
    ("UTF-8", "Utf8", ["UTF8"]),
    ("UTF-16", "Utf16(None)", ["UTF16"]),
    ("UTF-16LE", "Utf16(Some(ByteOrder.LittleEndian))", ["UTF16LE"]),
    ("UTF-16BE", "Utf16(Some(ByteOrder.BigEndian))", ["UTF16BE"]),
    ("UTF-32", "Utf32(None)", ["UTF32"]),
    ("UTF-32LE", "Utf32(Some(ByteOrder.LittleEndian))", ["UTF32LE"]),
    ("UTF-32BE", "Utf32(Some(ByteOrder.BigEndian))", ["UTF32BE"]),
    ("GB18030", "Gb18030(false)", []),
    ("GBK", "Gb18030(true)", []),
    ("BIG5", "Big5", ["BIG-5"]),
    ("SHIFT_JIS", "ShiftJis", ["SHIFT-JIS", "SJIS", "MS_KANJI"]),
    ("EUC-JP", "EucJp", ["EUCJP"]),
    ("ISO-2022-JP", "Iso2022Jp", []),
    ("EUC-KR", "EucKr", ["EUCKR"]),
]


def read_index(path: Path) -> dict[int, int]:
    records = {}
    previous = -1
    # A literal U+0085 in the descriptive column is not a record delimiter.
    for line in path.read_text().split("\n"):
        fields = line.split("#", 1)[0].split()
        if not fields:
            continue
        pointer, code = int(fields[0]), int(fields[1], 16)
        if pointer <= previous or not (0 <= code <= 0x10FFFF and not 0xD800 <= code <= 0xDFFF):
            raise ValueError(f"invalid index record: {path}: {line}")
        records[pointer] = code
        previous = pointer
    return records


def reverse_index(records: dict[int, int], kind: str = "") -> dict[int, int]:
    result = {}
    last = {0x2550, 0x255E, 0x2561, 0x256A, 0x5341, 0x5345}
    for pointer, code in sorted(records.items()):
        if kind == "shift-jis" and 8272 <= pointer <= 8835:
            continue
        if kind == "big5" and pointer < 32 * 157:
            continue
        if code not in result or (kind == "big5" and code in last):
            result[code] = pointer
    return result


def pack_forward(records: dict[int, int], size: int) -> bytes:
    if any(pointer < 0 or pointer >= size for pointer in records):
        raise ValueError("index pointer exceeds the selected codec's range")
    return struct.pack(f"<{size}I", *(records.get(pointer, 0xFFFFFFFF) for pointer in range(size)))


def pack_reverse(records: dict[int, int]) -> bytes:
    return b"".join(struct.pack("<II", code, pointer) for code, pointer in sorted(records.items()))


def encoding_names(source: Path):
    registered = {
        item["name"].lower()
        for group in json.loads((source / "encodings.json").read_text())
        for item in group["encodings"]
    }
    names = list(BASE_ENCODINGS)
    for table, (canonical, index) in enumerate(SINGLE_BYTE):
        if index not in registered:
            raise ValueError(f"single-byte encoding missing from encodings.json: {index}")
        aliases = [index.upper()]
        if canonical.startswith("ISO-"):
            aliases.extend([canonical.replace("ISO-", "ISO"), canonical.replace("ISO-", "ISO_")])
        if canonical == "MACROMAN":
            aliases.extend(["MAC", "CSMACINTOSH"])
        if canonical == "CP866":
            aliases.append("866")
        names.append((canonical, f"SingleByte({table})", aliases))
    return sorted(
        (canonical, kind, sorted({canonical, *aliases})) for canonical, kind, aliases in names
    )


def generate_encoding(source: Path, cone: Path):
    destination = cone / "src/data/encoding"
    destination.mkdir(parents=True, exist_ok=True)
    single_forward = bytearray()
    single_reverse = bytearray()
    header = bytearray()
    corpus = []
    for canonical, index in SINGLE_BYTE:
        records = read_index(source / f"index-{index}.txt")
        single_forward.extend(pack_forward(records, 128))
        reverse = pack_reverse(reverse_index(records))
        header.extend(struct.pack("<II", len(single_reverse), len(reverse) // 8))
        single_reverse.extend(reverse)
        corpus.append(
            canonical
            + ";"
            + ";".join(f"{records[byte]:X}" if byte in records else "-" for byte in range(128))
        )
    (destination / "single-decode.bin").write_bytes(single_forward)
    (destination / "single-encode.bin").write_bytes(header + single_reverse)
    test_data = cone / "tests/data"
    test_data.mkdir(parents=True, exist_ok=True)
    (test_data / "single-byte.txt").write_text("\n".join(corpus) + "\n")
    for index, size in (
        ("gb18030", 126 * 190),
        ("big5", 126 * 157),
        ("euc-kr", 126 * 190),
        ("jis0208", 11280),
        ("jis0212", 94 * 94),
        ("iso-2022-jp-katakana", 63),
    ):
        records = read_index(source / f"index-{index}.txt")
        (destination / f"{index}-decode.bin").write_bytes(pack_forward(records, size))
        if index not in ("jis0212", "iso-2022-jp-katakana"):
            kind = "big5" if index == "big5" else ""
            (destination / f"{index}-encode.bin").write_bytes(
                pack_reverse(reverse_index(records, kind))
            )
        if index == "jis0208":
            (destination / "shift-jis-encode.bin").write_bytes(
                pack_reverse(reverse_index(records, "shift-jis"))
            )
            if any(pointer >= 8836 for pointer in reverse_index(records).values()):
                raise ValueError(
                    "EUC-JP/ISO-2022-JP reverse index has a pointer outside JIS X 0208"
                )
    ranges = read_index(source / "index-gb18030-ranges.txt")
    if list(ranges.values()) != sorted(ranges.values()):
        raise ValueError("GB18030 code point ranges are not ordered")
    (destination / "gb18030-ranges.bin").write_bytes(
        b"".join(struct.pack("<II", pointer, code) for pointer, code in ranges.items())
    )
    names = encoding_names(source)
    lines = [
        "// Generated from the fixed WHATWG indexes; see vendor/text_backend/encoding/LICENSE.",
        "package scoop.charset",
        "",
        "import scoop.bytes.ByteOrder",
        "",
        "internal fun resolveCharset(name: String): CharsetDescriptor {",
        "    val key = asciiCharsetName(name)",
        "    return when (key) {",
    ]
    for canonical, kind, aliases in names:
        for alias in aliases:
            lines.append(
                f'        case {json.dumps(alias)} -> CharsetDescriptor("{canonical}", Encoding.{kind})'
            )
    lines.extend(
        [
            "        else -> throw UnsupportedCharsetException(name)",
            "    }",
            "}",
            "",
            "internal fun registeredCharsetNames(): Array<String> = [",
        ]
    )
    lines.extend(
        "    " + ", ".join(json.dumps(alias) for alias in aliases) + "," for _, _, aliases in names
    )
    lines[-1] = lines[-1].removesuffix(",")
    lines.append("]\n")
    (cone / "src/codec/names.scoop").write_text("\n".join(lines))
    readme = [
        "# 字符集名称",
        "",
        f"普通 Scoop 转换器采用 WHATWG Encoding 固定提交 `{COMMIT}` 的映射和 codec 算法。下面是全部 **43 个 canonical name** 及显式别名，ASCII 大小写无关，不去除空白、不模糊匹配、不回退 locale。",
        "",
        "UTF 无字节序名称须提供 BOM 或显式字节序。ASCII 拒绝高位字节；真正的 ISO-8859-1 保留 C1 控制，不把这些名称转成 Windows-1252。",
        "",
        "| Canonical name | 名称与别名 |",
        "| --- | --- |",
    ]
    readme.extend(f"| {canonical} | {'、'.join(aliases)} |" for canonical, _, aliases in names)
    readme.extend(
        [
            "",
            "GB18030 使用标准定义的带兼容差异的 2022 映射：两字节采用更新，A3 A0 对应 U+3000，四字节保留标准范围映射，U+E5E5 不可编码，其余标准列出的 18 个 PUA 有非对称编码。GBK 使用相同 decoder，encoder 仅输出 GBK 集合及欧元单字节 80。",
            "",
            "Big5 使用 HKSCS 扩展及四个双标量映射，反向查表执行标准的范围排除和重复指针选择。Shift_JIS 的 EUDC 私用字符可解码但不可编码；EUC-JP 可解码 JIS X 0212，encoder 不输出该集合。ISO-2022-JP 采用标准状态、重消费及收尾；EUC-KR 使用 Windows-949 扩展。CP1258 不隐式分解或规范化。",
            "",
            "严格表示拒绝标准中的非法单元／不可表示标量，不要求非双射映射往返相等。仅接受上表名称，未列出的历史／厂商／年份变体不映射成近似编码；不提供 replacement、x-user-defined、转换后缀或浏览器编码猜测。",
            "",
            "依据：[WHATWG Encoding](https://encoding.spec.whatwg.org/)；原始标准、索引及许可位于 [vendor/text_backend/encoding](../../vendor/text_backend/encoding)。",
            "",
        ]
    )
    (cone / "ENCODINGS.md").write_text("\n".join(readme))
