import struct
import unittest

from compare import read_answers


class CompareAnswersTests(unittest.TestCase):
    def test_reads_complete_answers(self) -> None:
        answers = [b"a", b"!invalid", b""]
        data = b"".join(struct.pack("<I", len(answer)) + answer for answer in answers)
        self.assertEqual(read_answers(data, "paths-swift-0", len(answers)), answers)

    def test_rejects_truncated_length(self) -> None:
        with self.assertRaisesRegex(SystemExit, "paths-swift-0: truncated length of answer 2"):
            read_answers(b"\x01\0\0\0a\x05\0", "paths-swift-0", 2)

    def test_rejects_truncated_payload(self) -> None:
        with self.assertRaisesRegex(
            SystemExit, "paths-rust-0: truncated answer 1, expected 5 bytes, got 1"
        ):
            read_answers(b"\x05\0\0\0a", "paths-rust-0", 1)

    def test_rejects_incorrect_count(self) -> None:
        with self.assertRaisesRegex(SystemExit, "paths-rust-0: 1 answers for 2 cases"):
            read_answers(b"\x01\0\0\0a", "paths-rust-0", 2)
