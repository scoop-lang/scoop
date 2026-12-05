"""Checks for the text generator's actual UCD conversions and private layouts."""

import struct
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from text_data.unicode import (
    apply_enum,
    composition_pairs,
    flatten_decompositions,
    pack_mapping,
    scalars,
)


class UnicodeTableTests(unittest.TestCase):
    def test_decomposition_flattens_recursion_and_hangul(self):
        self.assertEqual(
            {0xC5: (0x41, 0x30A), 0x212B: (0x41, 0x30A), 0x1234: (0x1100, 0x1161, 0x11A8)},
            flatten_decompositions({0xC5: (0x41, 0x30A), 0x212B: (0xC5,), 0x1234: (0xAC01,)}),
        )

    def test_decomposition_reports_a_real_cycle(self):
        with self.assertRaisesRegex(ValueError, "cyclic"):
            flatten_decompositions({0x41: (0x42,), 0x42: (0x41,)})

    def test_composition_uses_direct_pairs_and_full_exclusions(self):
        self.assertEqual(
            {(0x41, 0x30A): 0xC5},
            composition_pairs(
                {0xC5: (0x41, 0x30A), 0x344: (0x308, 0x301), 0x212B: (0xC5,)}, {0x344}
            ),
        )

    def test_mapping_pool_deduplicates_sequences_and_omits_identity(self):
        records, pool = pack_mapping({0x41: (0x41,), 0xC5: (0x41, 0x30A), 0x212B: (0x41, 0x30A)})
        self.assertEqual(struct.pack("<IIIIII", 0xC5, 0, 2, 0x212B, 0, 2), records)
        self.assertEqual(struct.pack("<II", 0x41, 0x30A), pool)

    def test_missing_defaults_precede_explicit_property_records(self):
        with tempfile.TemporaryDirectory() as temporary:
            source = Path(temporary) / "DerivedBidiClass.txt"
            source.write_text(
                "# @missing: 0000..0003; Left_To_Right\n# @missing: 0002..0003; Right_To_Left\n0002; L\n"
            )
            properties = [9, 9, 9, 9]
            apply_enum(properties, source, ["L", "R"], ["Left_To_Right", "Right_To_Left"], 16)
            self.assertEqual([9, 9, 9, 0x10009], properties)

    def test_output_mappings_only_contain_unicode_scalars(self):
        self.assertEqual((0x41, 0x1F600), scalars("0041 1F600"))
        for invalid in ("D800", "110000", "0041 DFFF"):
            with self.assertRaises(ValueError):
                scalars(invalid)


if __name__ == "__main__":
    unittest.main()
