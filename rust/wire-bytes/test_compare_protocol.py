import struct
import unittest

from compare_protocol import decode_answers


class DecodeAnswersTests(unittest.TestCase):
    def test_decodes_empty_and_refused_answers(self) -> None:
        data = b"".join(
            (
                struct.pack("<I", 0),
                struct.pack("<I", 0xFFFFFFFF),
                struct.pack("<I", 1) + b"a",
            )
        )

        self.assertEqual(decode_answers(data), [b"", None, b"a"])

    def test_rejects_incomplete_response_size(self) -> None:
        with self.assertRaisesRegex(ValueError, "incomplete response size"):
            decode_answers(b"\x01\x00\x00")

    def test_rejects_incomplete_response_payload(self) -> None:
        data = struct.pack("<I", 5) + b"a"

        with self.assertRaisesRegex(ValueError, "incomplete response payload"):
            decode_answers(data)
