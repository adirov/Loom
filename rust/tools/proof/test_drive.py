import contextlib
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import drive


class DriveProofTests(unittest.TestCase):
    def compare(self, changes):
        original = Path.write_text
        expected = [(source, steps, flags) for source, steps in drive.cases()
                    for flags in ([], ["--json"], ["--frames"], ["--frames", "--json"])]
        calls = []
        reply = (0, "Hello 🌍\n".encode("utf-8"), b"")

        def write(path, content, encoding=None, **kwargs):
            return original(path, content, encoding=encoding or "cp1251", **kwargs)

        def run(args, **kwargs):
            index, side = divmod(len(calls), 2)
            source, steps, flags = expected[index]
            at = 2 if side else 3
            self.assertEqual(args[at].read_bytes(), source.replace("\n", os.linesep).encode("utf-8"))
            self.assertEqual(args[at + 1:], ["--steps", json.dumps(steps), *flags])
            calls.append(args)
            return subprocess.CompletedProcess(args, *(changes.get(index, reply) if side else reply))

        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            log = root / "diff"
            with patch.object(Path, "write_text", write), patch.object(drive.subprocess, "run", run), contextlib.redirect_stdout(io.StringIO()):
                result = drive.compare(root / "desktop", root / "rust", log)
            self.assertEqual(len(calls), 2 * len(expected))
            return result, [json.loads(line) for line in log.read_text(encoding="utf-8").splitlines()]

    def test_all_fixtures_use_utf8_in_legacy_locale(self):
        result, log = self.compare({})
        self.assertTrue(result)
        self.assertEqual(log, [])

    def test_comparison_still_reports_stdout_stderr_and_exit_differences(self):
        case = next(i for i, (source, _) in enumerate(drive.cases()) if "🌍" in source)
        first = 4 * case
        replies = {
            first: (0, "Other 🌍\n".encode("utf-8"), b""),
            first + 1: (0, "Hello 🌍\n".encode("utf-8"), "échec".encode("utf-8")),
            first + 2: (7, "Hello 🌍\n".encode("utf-8"), b""),
        }
        result, log = self.compare(replies)
        self.assertFalse(result)
        self.assertEqual([row["case"] for row in log], [case, case, case])
        self.assertEqual([row["flags"] for row in log], [[], ["--json"], ["--frames"]])
        self.assertEqual([row["output"][1] for row in log],
                         [[code, out.decode("utf-8"), err.decode("utf-8")] for code, out, err in replies.values()])


if __name__ == "__main__":
    unittest.main()
