import contextlib
import io
import json
from pathlib import Path
import subprocess
import unittest
from unittest.mock import patch

import compare_ast


class StructuralEditProofTests(unittest.TestCase):
    def compare(self, differs=False):
        calls = []

        def run(args, **kwargs):
            root = Path(kwargs["cwd"])
            card = (root / "card.loom").read_bytes()
            other = (root / "other.loom").read_bytes()
            self.assertIn("Hi 🐝".encode("utf-8"), card)
            self.assertNotIn(b"\r", card)
            self.assertEqual(other, b'Text("Other")\n')
            edits = json.loads(args[3])
            for edit in edits:
                if "offset" in edit:
                    prefix = card.decode("utf-8").split('Text("Other")')[0]
                    self.assertEqual(int(edit["offset"]), len(prefix.encode("utf-16-le")) // 2)
            calls.append((args[0], "--json" in args))
            if differs and args[0] == "rust":
                (root / "card.loom").write_bytes(b"different")
            return subprocess.CompletedProcess(args, 0, b"same", b"")

        with patch.object(compare_ast.subprocess, "run", side_effect=run), contextlib.redirect_stdout(io.StringIO()):
            result = compare_ast.compare("swift", "rust")
        self.assertEqual(len(calls), 116)
        self.assertEqual(calls.count(("swift", True)), 29)
        self.assertEqual(calls.count(("rust", True)), 29)
        return result

    def test_identical_utf8_fixtures_with_exact_offsets(self):
        self.assertTrue(self.compare())

    def test_different_files_still_fail(self):
        self.assertFalse(self.compare(differs=True))


if __name__ == "__main__":
    unittest.main()
