import pathlib
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import find


class FindReportTests(unittest.TestCase):
    def compare(self, differing):
        seen = []
        with tempfile.TemporaryDirectory() as temp:
            diff = pathlib.Path(temp) / "diff.txt"

            def run(args, **kwargs):
                query = " ".join(args[2:args.index("--repo")])
                seen.append(query)
                reply = b"right" if str(args[0]) == "rust" and query in differing else b"left"
                return subprocess.CompletedProcess(args, 0, reply, b"")

            with patch.object(find.subprocess, "run", side_effect=run):
                result = find.compare(pathlib.Path("swift"), pathlib.Path("rust"), pathlib.Path("profile"), None, diff)
            return result, diff.read_bytes().decode("utf-8"), seen

    def test_matching_replies_still_pass(self):
        result, report, seen = self.compare(set())
        self.assertTrue(result)
        self.assertEqual(report, "")
        self.assertIn("É.Chat", seen)
        self.assertIn("é.CHAT", seen)

    def test_unicode_mismatches_are_reported(self):
        result, report, seen = self.compare({"É.Chat", "é.CHAT"})
        self.assertFalse(result)
        self.assertEqual(report.count("É.Chat"), 2)
        self.assertEqual(report.count("é.CHAT"), 2)
        self.assertEqual(len(report.splitlines()), 4)
        self.assertEqual(len(seen), 28)

    def test_ascii_mismatch_still_fails(self):
        result, report, _ = self.compare({"chat"})
        self.assertFalse(result)
        self.assertEqual(len(report.splitlines()), 2)
        self.assertIn("chat", report)


if __name__ == "__main__":
    unittest.main()
