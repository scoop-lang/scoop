#!/usr/bin/env python3
"""Generate exact 128-bit lower bounds for std's decimal-to-binary interval."""

from pathlib import Path


def main():
    output = bytearray()
    for exponent in range(-343, 309):
        numerator = 10**exponent if exponent >= 0 else 1
        denominator = 1 if exponent >= 0 else 10**-exponent
        order = numerator.bit_length() - denominator.bit_length()
        if order >= 0:
            if numerator < denominator << order:
                order -= 1
        elif numerator << -order < denominator:
            order -= 1
        scale = order - 127
        assert scale == ((exponent * 217706) >> 16) - 127
        word = (
            numerator // (denominator << scale)
            if scale >= 0
            else (numerator << -scale) // denominator
        )
        assert 1 << 127 <= word < 1 << 128
        output += word.to_bytes(16, "big")
    path = Path(__file__).resolve().parents[1] / "sysroot/src/scoop.std/src/text/decimal_powers.bin"
    path.write_bytes(output)


if __name__ == "__main__":
    main()
