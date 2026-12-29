import io
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest.mock import patch

import bench
import compare


class TextTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.out = Path(directory.name)
        path = self.out / "text.cases"
        compare.make_text_cases(path)
        self.inputs = path.read_bytes().splitlines()
        replies = {b"W": b"W\nS\t0..0\nF\t-\n", b"C": b"C\t1\tthe\n"}
        self.output = b"".join(replies[row.split(b"\t")[0]] for row in self.inputs)

    def matches(self, swift, rust):
        replies = [subprocess.CompletedProcess([], 0, output) for output in (swift, rust)]
        with patch("compare.subprocess.run", side_effect=replies), redirect_stderr(io.StringIO()):
            ok, count = compare.compare_text(Path("swift"), Path("rust"), self.out)
        self.assertEqual(count, len(self.inputs))
        return ok

    def test_empty_word_list_and_windows_line_endings(self):
        self.assertTrue(self.matches(self.output, self.output.replace(b"\n", b"\r\n")))

    def test_both_programs_lose_or_repeat_a_reply(self):
        rows = self.output.splitlines(keepends=True)
        for output in (b"", b"".join(rows[:-1]), self.output + rows[-1], self.output.replace(rows[1], rows[0], 1)):
            with self.subTest(length=len(output)):
                self.assertFalse(self.matches(output, output))

    def test_same_malformed_row_on_both_sides(self):
        for before, after in [(b"W", b"Warning"), (b"S\t0..0", b"S"), (b"S\t0..0", b"S\t0.."),
                              (b"F\t-", b"F\t2\tx"), (b"C\t1\tthe", b"C\t1\t")]:
            with self.subTest(row=after):
                output = self.output.replace(before, after, 1)
                self.assertFalse(self.matches(output, output))

    def test_different_answers_with_the_right_tags(self):
        self.assertFalse(self.matches(self.output, self.output.replace(b"C\t1", b"C\t0", 1)))


class DictionaryTests(unittest.TestCase):
    def compare_replies(self, swift, rust):
        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder)
            fixtures = out / "fixtures"
            fixtures.mkdir()
            for suffix in ("aff", "dic", "words"):
                (fixtures / ("case." + suffix)).write_text("one\n")
            args = ["compare.py", str(out), "--fixtures", str(fixtures),
                    "--swift-sources", str(out), "--case", "case"]
            stdout, stderr = io.StringIO(), io.StringIO()
            with patch.object(sys, "argv", args), \
                    patch.object(compare, "build_programs", return_value=(Path("swift"), Path("rust"))), \
                    patch.object(compare, "compare_text", return_value=(True, 0)), \
                    patch.object(compare, "run_case", side_effect=[swift, rust]), \
                    redirect_stdout(stdout), redirect_stderr(stderr):
                status = compare.main()
            return status, stdout.getvalue(), stderr.getvalue()

    def test_invalid_refusal_has_no_trailing_replies(self):
        refusal = ["!invalid"]
        extra = ["!invalid", "unexpected extra reply"]
        self.assertEqual(self.compare_replies(refusal, refusal)[0], 0)
        for swift, rust in ((refusal, extra), (extra, refusal), (extra, extra)):
            with self.subTest(swift=swift, rust=rust):
                status, output, error = self.compare_replies(swift, rust)
                self.assertEqual(status, 1)
                self.assertNotIn("zero differences", output)
                self.assertIn("invalid dictionary reply count", error)

    def test_normal_dictionary_replies_still_compare(self):
        rows = ["ok 1", "1"]
        self.assertEqual(self.compare_replies(rows, rows)[0], 0)
        self.assertEqual(self.compare_replies(rows, ["ok 1", "0"])[0], 1)


class BenchmarkTests(unittest.TestCase):
    report = "read 0.1\naccepts 0\nsuggestions 0.002\ncounts 14 42 100 42 100\n"

    def test_one_sample_per_process(self):
        times, counts = bench.parse_timing(self.report.replace("\n", "\r\n"))
        self.assertEqual(times, {"read": 0.1, "accepts": 0, "suggestions": 0.002})
        self.assertEqual(counts, (14, 42, 100, 42, 100))

    def test_invalid_sample_or_counts(self):
        for replacement in ("read", "read 1 2", "read 1\nread 2", "read nan", "read inf", "read -1", "other 0"):
            with self.subTest(replacement=replacement), self.assertRaises(RuntimeError):
                bench.parse_timing(self.report.replace("read 0.1", replacement))
        for counts in ("", "14 42 100 42", "14 42 100 42 100 1", "14 42 100 42 99", "14 42 x 42 x", "-1 42 100 42 100"):
            with self.subTest(counts=counts), self.assertRaises(RuntimeError):
                bench.parse_timing(self.report.replace("14 42 100 42 100", counts))

    @patch("bench.os.name", "posix")
    @patch("bench.measure")
    def test_peak_is_already_in_bytes(self, measure):
        measure.return_value = self.report, "0.12", 3407872
        self.assertEqual(bench.run_with_peak_rss(["answers", "--time"]), (self.report, 3407872))
        measure.assert_called_once_with("answers", "--time")


if __name__ == "__main__":
    unittest.main()
