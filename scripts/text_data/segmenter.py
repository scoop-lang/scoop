"""Convert the fixed ICU4X 2.4 V2 rules and five dictionaries."""

import re
import struct
from pathlib import Path

from .literals import byte_literals, byte_pages


def codepoint_map(index: list[int], data: bytes, high_start: int, fast: bool) -> bytes:
    values = bytearray(0x110000)
    fast_max = 0xFFFF if fast else 0xFFF
    for code in range(0x110000):
        if code <= fast_max:
            position = index[code >> 6] + (code & 63)
        elif code >= high_start:
            position = len(data) - 2
        else:
            first = (code >> 14) + (1020 if fast else 64)
            block = index[index[first] + ((code >> 9) & 31)]
            third = (code >> 4) & 31
            if block & 0x8000:
                block = (block & 0x7FFF) + (third & ~7) + (third >> 3)
                third &= 7
                offset = (index[block] << (2 + 2 * third)) & 0x30000
                offset |= index[block + 1 + third]
            else:
                offset = index[block + third]
            position = offset + (code & 15)
        values[code] = data[position]
    return bytes(values)


def rule_data(path: Path):
    text = path.read_text()
    if "SegmenterStateMachine {" not in text:
        raise ValueError("expected the ICU4X 2.4 V2 state machine")
    literals = byte_literals(text)
    if len(literals) not in (4, 5):
        raise ValueError("unexpected ICU4X rule literal layout")
    index_bytes, data, states, transitions = literals[:4]
    index = list(struct.unpack(f"<{len(index_bytes) // 2}H", index_bytes))
    high_start = int(re.search(r"high_start: (\d+)u32", text)[1])
    fast = "TrieType::Fast" in text
    properties = codepoint_map(index, data, high_start, fast)
    shift = int(re.search(r"pseudo_symbol_shift: (\d+)u8", text)[1])
    pseudo_map = literals[4] if len(literals) == 5 else b""
    mapped = bytearray()
    for symbol in properties:
        if symbol >= shift and pseudo_map:
            offset = (symbol - shift) * 2
            mapped.extend(pseudo_map[offset : offset + 2])
        else:
            mapped.extend((symbol, 0))
    count = len(states) // 3
    if int(re.search(r"num_lookaheads: (\d+)usize", text)[1]) != 0:
        raise ValueError("the selected V2 rules no longer have the expected lookahead layout")
    if (
        len(states) % 3
        or len(transitions) % count
        or any(next_state != 255 and next_state >= count for next_state in transitions)
    ):
        raise ValueError("invalid rule state references")
    if any(
        states[index + 1 : index + 3] != b"\0\0" or states[index] >> 3 != 31
        for index in range(0, len(states), 3)
    ):
        raise ValueError("unexpected acceptance or lookahead encoding")
    if any(
        mapped[index] >= len(transitions) // count or mapped[index + 1] > 5
        for index in range(0, len(mapped), 2)
    ):
        raise ValueError("invalid mapped rule symbol")
    return byte_pages(bytes(mapped), 2), states[::3], transitions


def dictionary_data(source: Path, destination: Path):
    auto = byte_literals((source / "segmenter_dictionary_auto_v2.rs.data").read_text())
    extended = byte_literals((source / "segmenter_dictionary_extended_v2.rs.data").read_text())
    if len(auto) != 2 or len(extended) != 9 or len(auto[1]) % 2:
        raise ValueError("unexpected ICU4X 2.4 dictionary layout")
    (destination / "cjdict.bin").write_bytes(auto[1])
    scripts = {0x1000: "burmesedict", 0x1780: "khmerdict", 0xE81: "laodict", 0xE01: "thaidict"}
    seen = set()
    for offset in range(1, len(extended), 2):
        encoded = extended[offset]
        if len(encoded) % 3:
            raise ValueError("invalid dictionary CodePointULE alphabet")
        ranges = [
            int.from_bytes(encoded[index : index + 3], "little")
            for index in range(0, len(encoded), 3)
        ]
        if len(ranges) % 2 or ranges != sorted(ranges):
            raise ValueError("invalid dictionary alphabet ranges")
        alphabet = [
            code
            for start, end in zip(ranges[::2], ranges[1::2], strict=True)
            for code in range(start, end)
        ]
        script = scripts[alphabet[0]]
        if len(alphabet) > 128 or script in seen:
            raise ValueError("unexpected dictionary alphabet")
        seen.add(script)
        (destination / f"{script}-alphabet.bin").write_bytes(
            struct.pack(f"<{len(alphabet)}I", *alphabet)
        )
        (destination / f"{script}.bin").write_bytes(extended[offset + 1])
    if len(seen) != 4:
        raise ValueError("a selected dictionary is absent")


def generate_segmenter(source: Path, cone: Path):
    destination = cone / "src/data/segmenter"
    destination.mkdir(parents=True, exist_ok=True)
    for name in ("grapheme_cluster", "word"):
        properties, states, transitions = rule_data(source / f"segmenter_break_{name}_v2.rs.data")
        short = "grapheme" if name == "grapheme_cluster" else "word"
        for suffix, data in (
            ("properties", properties),
            ("states", states),
            ("transitions", transitions),
        ):
            (destination / f"{short}-{suffix}.bin").write_bytes(data)
    dictionary_data(source, destination)
