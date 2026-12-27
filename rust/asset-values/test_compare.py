import struct
import unittest
from unittest.mock import patch

from compare import REFUSED, measure, replies


@patch("compare.os.name", "posix")
@patch("compare.measure_bytes")
class StoreTimingTests(unittest.TestCase):
    def test_file_only_run_keeps_peak_without_timings(self, timed):
        timed.return_value = b"", b"", "0.00", 5 << 20
        self.assertEqual(measure("store", 43, "file", 0), (0, 0, 5))
        timed.assert_called_once_with("store", "43", "file", "0")

    def test_uses_the_reported_nanoseconds_and_accepts_a_final_row_without_newline(self, timed):
        timed.return_value = b"3000000 1\r\n1000000 1\r\n2000000 1", b"", "0.10", 23 << 20
        self.assertEqual(measure("store", 43, "file", 3), (2, 3, 23))

    def test_rejects_missing_extra_refused_or_malformed_rows(self, timed):
        for rounds, output in [(1, b""), (0, b"1 1\n"), (2, b"1 1\n"), (1, b"3 0"), (1, b"3 2"),
                               (1, b"1\n"), (1, b"-1 1\n"), (1, b"1 1 extra\n")]:
            with self.subTest(rounds=rounds, output=output), self.assertRaises(SystemExit):
                timed.return_value = output, b"", "0.00", 1024
                measure("store", 43, "file", rounds)


class ReplyTests(unittest.TestCase):
    def test_valid_records(self):
        for swift in (False, True):
            with self.subTest(swift=swift):
                flag = b"\x01" if swift else b""
                records = struct.pack("<I", REFUSED) + struct.pack("<I", 0) + flag + struct.pack("<I", 1) + flag + b"a"
                self.assertEqual(replies(records, swift), [(None, True), (b"", True), (b"a", True)])
        self.assertEqual(replies(struct.pack("<I", 1) + b"\x00a", True), [(b"a", False)])

    def test_short_final_payload(self):
        for swift in (False, True):
            with self.subTest(swift=swift):
                flag = b"\x01" if swift else b""
                records = struct.pack("<II", REFUSED, 5) + flag + b"a"
                with self.assertRaisesRegex(SystemExit, "expected 5 reply bytes.*got 1"):
                    replies(records, swift)

    def test_partial_length(self):
        for count in (1, 2, 3):
            with self.subTest(count=count), self.assertRaisesRegex(SystemExit, "incomplete reply length"):
                replies(struct.pack("<I", REFUSED) + bytes(count), False)

    def test_bad_swift_order(self):
        for flag in (b"", b"\x02"):
            with self.subTest(flag=flag), self.assertRaisesRegex(SystemExit, "missing or invalid order flag"):
                replies(struct.pack("<I", 0) + flag, True)


if __name__ == "__main__":
    unittest.main()
