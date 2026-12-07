"""Read the literal forms in the selected generated upstream text data."""

import ast
import re
import struct

BYTE_LITERAL = re.compile(r'b"(?:[^"\\]|\\.)*"')
STRING_LITERAL = r'"(?:[^"\\]|\\.)*"'


def byte_literals(text: str) -> list[bytes]:
    return [ast.literal_eval(match.group(0)) for match in BYTE_LITERAL.finditer(text)]


def numeric_tables(text: str):
    pattern = r"static\s+(\w+)\s*:[^=]+?=\s*&?\s*(?:Align\d+\s*\()?\s*(\[[\s\S]*?\])\s*\)?;"
    return {name: ast.literal_eval(body) for name, body in re.findall(pattern, text)}


def rust_string(literal: str) -> str:
    # Rust scalar escapes are the only syntax differing from these Python literals.
    literal = re.sub(
        r"\\u\{([0-9a-fA-F_]+)\}",
        lambda match: "\\U" + f"{int(match[1].replace('_', ''), 16):08x}",
        literal,
    )
    return ast.literal_eval(literal)


def byte_pages(values: bytes, width: int = 1) -> bytes:
    if len(values) != 0x110000 * width:
        raise ValueError("Unicode property map has the wrong length")
    pages = {}
    indexes = bytearray()
    for start in range(0, len(values), 256 * width):
        page = values[start : start + 256 * width]
        if page not in pages:
            pages[page] = len(pages)
        indexes.extend(struct.pack("<H", pages[page]))
    return bytes(indexes) + b"".join(pages)
