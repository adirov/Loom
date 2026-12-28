import contextlib
import io
import json
from pathlib import Path
import subprocess
import unittest
from unittest.mock import patch

import compare_ast


class StructuralEditProofTests(unittest.TestCase):
    def compare(self, differs=False, refuses=False, no_edit=False, failed_mode=None):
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
            output = args[args.index("--output") + 1] if "--output" in args else None
            if refuses or (output == "edited.loom" and failed_mode == ("--json" in args)):
                return subprocess.CompletedProcess(args, 7, b"", b"refused")
            if output == "edited.loom" and not no_edit:
                (root / output).write_bytes(card.replace(b".padding(2)", b".padding(2).padding(8)"))
            if output in ("other.loom", "a.txt", "never.loom"):
                return subprocess.CompletedProcess(args, 1, b"", b"invalid edit")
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

    def test_equal_refusals_do_not_prove_a_successful_edit(self):
        self.assertFalse(self.compare(refuses=True))

    def test_equal_success_without_an_output_file_is_not_enough(self):
        self.assertFalse(self.compare(no_edit=True))

    def test_positive_file_control_must_succeed_in_both_modes(self):
        for json_mode in (False, True):
            with self.subTest(json=json_mode):
                self.assertFalse(self.compare(failed_mode=json_mode))


if __name__ == "__main__":
    unittest.main()
