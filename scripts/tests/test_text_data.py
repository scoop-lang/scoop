"""Checks for the text generator's actual UCD conversions and private layouts."""

import struct
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from text_data.encoding import pack_forward, read_index, reverse_index
from text_data.idna import conformance_records, escaped_column
from text_data.literals import byte_literals, byte_pages, numeric_tables, rust_string
from text_data.unicode import (
    apply_enum,
    apply_normalization_properties,
    composition_pairs,
    flatten_decompositions,
    pack_mapping,
    scalars,
)


class UnicodeTableTests(unittest.TestCase):
    def test_nfc_quick_check_preserves_other_fields_and_uses_default_yes(self):
        with tempfile.TemporaryDirectory() as temporary:
            source = Path(temporary) / "DerivedNormalizationProps.txt"
            source.write_text(
                "# @missing: 0000..0003; NFC_QC; Y\n"
                "0000..0001; NFC_QC; N\n0002; NFC_QC; M\n0003; NFD_QC; N\n"
            )
            properties = [0x10101, 0x20202, 0x30303, 0x40404]
            apply_normalization_properties(properties, source)
            self.assertEqual([0x11101, 0x21202, 0x32303, 0x40404], properties)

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


class EncodingTableTests(unittest.TestCase):
    def test_index_control_description_is_not_a_new_record(self):
        with tempfile.TemporaryDirectory() as temporary:
            source = Path(temporary) / "index.txt"
            source.write_text("# Header\n0\t0x0085\t\u0085 (<control>)\n2\t0x20AC\t€\n")
            records = read_index(source)
            self.assertEqual({0: 0x85, 2: 0x20AC}, records)
            self.assertEqual(
                struct.pack("<III", 0x85, 0xFFFFFFFF, 0x20AC), pack_forward(records, 3)
            )

    def test_standard_reverse_index_exclusions_and_duplicates(self):
        self.assertEqual({0x41: 0}, reverse_index({0: 0x41, 1: 0x41}))
        self.assertEqual({0x41: 9000}, reverse_index({8272: 0x41, 9000: 0x41}, "shift-jis"))
        self.assertEqual(
            {0x41: 6000, 0x2550: 7000},
            reverse_index({100: 0x42, 6000: 0x41, 6001: 0x41, 6002: 0x2550, 7000: 0x2550}, "big5"),
        )


class UpstreamLiteralTests(unittest.TestCase):
    def test_fixed_literal_forms_preserve_bytes_and_unicode_scalars(self):
        self.assertEqual([b"\0\xff\n"], byte_literals(r'field: b"\0\xFF\n"'))
        self.assertEqual("A😀\0", rust_string(r'"A\u{1F600}\0"'))
        self.assertEqual(
            {"ROOT": [1, 2]}, numeric_tables("static ROOT: Align32<[u8; 2]> = Align32([1, 0x02]);")
        )

    def test_property_pages_share_defaults_and_keep_supplementary_offsets(self):
        values = bytearray(0x110000)
        values[0x1F600] = 7
        packed = byte_pages(bytes(values))
        self.assertEqual(8704 + 512, len(packed))
        page = struct.unpack_from("<H", packed, (0x1F600 >> 8) * 2)[0]
        self.assertEqual(7, packed[8704 + page * 256])
        self.assertEqual(0, struct.unpack_from("<H", packed, 2)[0])


class IdnaDataTests(unittest.TestCase):
    def test_escaped_columns_preserve_scalars_and_skip_only_unpaired_surrogates(self):
        self.assertEqual("A😀\0", escaped_column(r"A\uD83D\uDE00\u0000"))
        self.assertEqual("😀", escaped_column(r"\x{1F600}"))
        self.assertEqual("", escaped_column('""'))
        for source in (r"\uD800", r"\uDC00", r"\uD800a"):
            self.assertIsNone(escaped_column(source))

    def test_selected_profile_uses_ascii_status_and_explicit_root_exception(self):
        with tempfile.TemporaryDirectory() as temporary:
            source = Path(temporary) / "IdnaTestV2.txt"
            source.write_text(
                'X; x; []; x; []\n。; 。; [A4_2]; .; [A4_2]\n""; ""; []; ""; [A4_2]\n\\uD800; ; [P1]; ;\n'
                "a.b.; ; []; ; [A4_2]\na..b.; ; []; ; [A4_2]\n"
            )
            records, skipped = conformance_records(source)
            self.assertEqual(
                [
                    "58;78;78;0",
                    "3002;2E;2E;0",
                    ";;;1",
                    "61 2E 62 2E;61 2E 62 2E;61 2E 62 2E;0",
                    "61 2E 2E 62 2E;;;1",
                ],
                records,
            )
            self.assertEqual(1, skipped)


if __name__ == "__main__":
    unittest.main()
