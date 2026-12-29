import struct
import tempfile
import unittest
from pathlib import Path
from unittest import mock
import compare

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

    def test_requires_fresh_output_from_the_driver(self) -> None:
        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder)
            batch = "paths-rust-0"
            target = out / (batch + ".answers")
            target.write_bytes(struct.pack("<I", 3) + b"old")
            with mock.patch.object(compare, "out", out, create=True):
                with mock.patch.object(compare.subprocess, "run") as run:
                    with self.assertRaisesRegex(SystemExit, "paths-rust-0: driver did not write answers"):
                        compare.answers(Path("driver"), batch, [(b"p", b"different")])
                    run.assert_called_once_with([Path("driver"), out / (batch + ".cases"), target], check=True)

    def test_new_output_is_read_instead_of_the_previous_batch(self) -> None:
        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder)
            batch = "paths-rust-0"
            target = out / (batch + ".answers")
            target.write_bytes(struct.pack("<I", 3) + b"old")
            def write_answer(*args, **kwargs):
                self.assertFalse(target.exists())
                target.write_bytes(struct.pack("<I", 3) + b"new")
            with mock.patch.object(compare, "out", out, create=True), \
                    mock.patch.object(compare.subprocess, "run", side_effect=write_answer):
                self.assertEqual(compare.answers(Path("driver"), batch, [(b"p", b"different")]), [b"new"])
