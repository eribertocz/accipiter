"""Unit tests of the reference implementation of `acc-fp2` (RCP-3.3b), `scripts/fingerprint_reference.py`."""
import hashlib
import pathlib
import struct
import sys
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[2]))

import fingerprint_reference as reference  # noqa: E402  (the script lives in scripts/)

TEXT = {"name": "zone", "type": {"type": "text"}, "nullable": False}
NUMBER = {"name": "reading_count", "type": {"type": "integer", "bits": 64, "signed": True}, "nullable": True}
NORTH = [{"text": "North"}, {"integer": "1250"}]
SOUTH = [{"text": "South"}, None]


def float64(bits):
    """Return the encoding of a 64-bit float given by its bits."""
    return reference.encode_value({"float64": f"{bits:016x}"})


class EncodingTests(unittest.TestCase):
    """One test per row of the encoding table of RCP-3.3, with the rules under it."""

    def rcp_3_3b_null_is_tag_zero(self):
        """Null is the tag 0x00."""
        self.assertEqual(reference.encode_value(None), b"\x00")

    def rcp_3_3b_boolean_is_one_then_zero_or_one(self):
        """`boolean`: tag 0x01, then 0x01 true and 0x00 false."""
        self.assertEqual(reference.encode_value({"boolean": True}), b"\x01\x01")
        self.assertEqual(reference.encode_value({"boolean": False}), b"\x01\x00")

    def rcp_3_3b_integer_up_to_64_bits_takes_16_signed_bytes(self):
        """Integers of 8 to 64 bits: 16 signed big-endian bytes, unsigned 64-bit maximum included."""
        self.assertEqual(reference.encode_value({"integer": "-1"}), b"\x02" + b"\xff" * 16)
        self.assertEqual(
            reference.encode_value({"integer": str(2**64 - 1)}), b"\x02" + b"\x00" * 8 + b"\xff" * 8
        )
        with self.assertRaises(reference.EncodingError):
            reference.encode_value({"integer": str(2**64)})

    def rcp_3_3b_integer_of_128_bits_takes_32_signed_bytes(self):
        """128-bit integers: 32 signed big-endian bytes, signed minimum and unsigned maximum."""
        self.assertEqual(
            reference.encode_value({"integer128": str(-(2**127))}),
            b"\x02" + b"\xff" * 16 + b"\x80" + b"\x00" * 15,
        )
        self.assertEqual(
            reference.encode_value({"integer128": str(2**128 - 1)}), b"\x02" + b"\x00" * 16 + b"\xff" * 16
        )

    def rcp_3_3b_decimal_is_scale_then_unscaled_value(self):
        """`decimal`: tag 0x03, the scale in one unsigned byte, the unscaled value in 16 bytes."""
        encoded = reference.encode_value({"decimal": {"scale": 2, "unscaled": "-5"}})
        self.assertEqual(encoded, b"\x03\x02" + b"\xff" * 15 + b"\xfb")

    def rcp_3_3b_float_is_a_big_endian_double(self):
        """`float`: tag 0x04 and the 8 bytes of the double in network order."""
        self.assertEqual(float64(0x3FF0000000000000), b"\x04\x3f\xf0" + b"\x00" * 6)

    def rcp_3_3b_every_nan_is_the_canonical_nan(self):
        """Every NaN, of either width and any payload or sign, is 0x7FF8000000000000."""
        canonical = b"\x04\x7f\xf8" + b"\x00" * 6
        self.assertEqual(float64(0xFFF0000000000123), canonical)
        self.assertEqual(float64(0x7FF0000000000001), canonical)
        self.assertEqual(reference.encode_value({"float32": "ffc00001"}), canonical)

    def rcp_3_3b_negative_zero_is_positive_zero(self):
        """`-0.0` is encoded as `+0.0`."""
        self.assertEqual(float64(0x8000000000000000), b"\x04" + b"\x00" * 8)

    def rcp_3_3b_float_of_32_bits_is_widened_exactly(self):
        """A 32-bit value is widened exactly: 0.1f32 is not the double 0.1."""
        widened = reference.encode_value({"float32": "3dcccccd"})
        self.assertEqual(widened, b"\x04" + struct.pack(">d", struct.unpack(">f", bytes.fromhex("3dcccccd"))[0]))
        self.assertNotEqual(widened, b"\x04" + struct.pack(">d", 0.1))

    def rcp_3_3b_text_is_a_byte_length_then_utf8(self):
        """`text`: tag 0x05, the length in UTF-8 bytes (4, big-endian), the UTF-8."""
        self.assertEqual(reference.encode_value({"text": "é"}), b"\x05\x00\x00\x00\x02\xc3\xa9")

    def rcp_3_3b_date_is_four_signed_bytes(self):
        """`date`: tag 0x06 and the days since 1970-01-01 in 4 signed bytes."""
        self.assertEqual(reference.encode_value({"date": -1}), b"\x06\xff\xff\xff\xff")

    def rcp_3_3b_timestamps_are_eight_signed_bytes_with_their_own_tag(self):
        """`timestamp` with time zone is tag 0x07, without is 0x08; both 8 signed bytes."""
        self.assertEqual(reference.encode_value({"timestamp_with_time_zone": "1"}), b"\x07" + b"\x00" * 7 + b"\x01")
        self.assertEqual(reference.encode_value({"timestamp_without_time_zone": "-1"}), b"\x08" + b"\xff" * 8)

    def rcp_3_3b_time_is_eight_signed_bytes_of_microseconds(self):
        """`time`: tag 0x09 and the microseconds since midnight in 8 bytes."""
        self.assertEqual(reference.encode_value({"time": "256"}), b"\x09" + b"\x00" * 6 + b"\x01\x00")

    def rcp_3_3b_binary_is_a_length_then_the_bytes(self):
        """`binary`: tag 0x0A, the length (4 bytes), the bytes."""
        self.assertEqual(reference.encode_value({"binary": "00ff"}), b"\x0a\x00\x00\x00\x02\x00\xff")

    def rcp_3_3b_uuid_is_its_sixteen_bytes(self):
        """`uuid`: tag 0x0B and its 16 bytes."""
        self.assertEqual(reference.encode_value({"uuid": "00" * 15 + "01"}), b"\x0b" + b"\x00" * 15 + b"\x01")

    def rcp_3_3b_interval_is_months_days_nanoseconds(self):
        """`interval`: tag 0x0C, months and days in 4 signed bytes, nanoseconds in 8."""
        encoded = reference.encode_value({"interval": {"months": 1, "days": -1, "nanoseconds": "2"}})
        self.assertEqual(encoded, b"\x0c\x00\x00\x00\x01\xff\xff\xff\xff" + b"\x00" * 7 + b"\x02")

    def rcp_3_3b_list_is_a_count_then_each_element(self):
        """`list`: tag 0x0D, the number of elements, each element; a null element is 0x00."""
        encoded = reference.encode_value({"list": [{"boolean": True}, None]})
        self.assertEqual(encoded, b"\x0d\x00\x00\x00\x02\x01\x01\x00")


class ConstructionTests(unittest.TestCase):
    """The schema hash, the sum and the final digest of `acc-fp2`."""

    def rcp_3_3b_schema_hash_uses_canonical_json_of_the_type(self):
        """The type is the RFC 8785 canonical JSON of the column object without name and nullable."""
        self.assertEqual(
            reference.type_text({"type": "integer", "signed": True, "bits": 64}),
            '{"bits":64,"signed":true,"type":"integer"}',
        )
        expected = hashlib.sha256(
            b"\x00\x00\x00\x01" + b"\x00\x00\x00\x04zone" + b"\x00\x00\x00\x0f" + b'{"type":"text"}' + b"\x00"
        ).digest()
        self.assertEqual(reference.schema_hash([TEXT]), expected)

    def rcp_3_3b_key_stream_is_the_one_of_nist_sp_800_38a(self):
        """Example F.5.5 of NIST SP 800-38A, AES-256 in counter mode: each plaintext block, combined
        by exclusive-or with its ciphertext block, is the key stream."""
        key = bytes.fromhex("603deb1015ca71be2b73aef0857d77811f352c073b6108d72d9810a30914dff4")
        counter = bytes.fromhex("f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff")
        plaintext = bytes.fromhex("6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51")
        ciphertext = bytes.fromhex("601ec313775789a5b7a7f504bbf3d228f443e3ca4d62b59aca84e990cacaf5c5")
        expected = bytes(left ^ right for left, right in zip(plaintext, ciphertext, strict=True))
        self.assertEqual(reference.key_stream(key, counter, 32), expected)

    def rcp_3_3b_element_hash_takes_its_key_and_counter_from_the_sha_384_of_the_row(self):
        """The seed is the SHA-384 of `acc-fp2` and the row; its counter increases by one."""
        seed = hashlib.sha384(b"acc-fp2row").digest()
        following = (int.from_bytes(seed[32:], "big") + 1) % 2**128
        lanes = struct.pack("<1024I", *reference.element_hash(b"row"))
        self.assertEqual(lanes[:16], reference.key_stream(seed[:32], seed[32:], 16))
        self.assertEqual(lanes[16:32], reference.key_stream(seed[:32], following.to_bytes(16, "big"), 16))

    def rcp_3_3b_empty_result_digests_zero_lanes(self):
        """An empty result is the SHA-256 of the schema hash, eight zero bytes and 4096 zero bytes."""
        expected = hashlib.sha256(reference.schema_hash([TEXT]) + b"\x00" * 8 + b"\x00" * 4096).hexdigest()
        self.assertEqual(reference.fingerprint([TEXT], []), "acc-fp2:" + expected)

    def rcp_3_3b_vectors_are_reproduced(self):
        """Every stored vector of `conformance/golden/fingerprint/` is the computed one."""
        self.assertEqual(reference.failures(reference.VECTORS), [])

    def rcp_3_1_row_order_does_not_change_the_fingerprint(self):
        """Case 1: the same rows in another order give the same fingerprint."""
        columns = [TEXT, NUMBER]
        self.assertEqual(
            reference.fingerprint(columns, [NORTH, SOUTH]), reference.fingerprint(columns, [SOUTH, NORTH])
        )

    def rcp_3_1_renamed_column_changes_the_fingerprint(self):
        """Case 5: a renamed column changes the fingerprint."""
        renamed = dict(TEXT, name="area")
        self.assertNotEqual(
            reference.fingerprint([TEXT, NUMBER], [NORTH]), reference.fingerprint([renamed, NUMBER], [NORTH])
        )

    def rcp_3_4_repeated_row_changes_the_fingerprint(self):
        """Case 3: two identical rows against one give different fingerprints."""
        columns = [TEXT, NUMBER]
        self.assertNotEqual(reference.fingerprint(columns, [NORTH]), reference.fingerprint(columns, [NORTH, NORTH]))


if __name__ == "__main__":
    unittest.main()
