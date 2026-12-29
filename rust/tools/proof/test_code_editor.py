import contextlib
import io
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch


SCRIPT = Path(__file__).with_name("code_editor.py").resolve()


class CodeEditorCoverageTests(unittest.TestCase):
    def run_comparison(self, swift_mode="complete", rust_mode="complete", strict=False, steps=2):
        with tempfile.TemporaryDirectory() as folder:
            destination = Path(folder).resolve()
            argv = [str(SCRIPT), str(destination), "--built", "--scripts", "1", "--steps", str(steps)]
            if strict:
                argv.append("--strict-search")

            def driver(args, **kwargs):
                mode = swift_mode if Path(args[0]).name == "swift-reference" else rust_mode
                commands = kwargs["input"].splitlines()
                rows = ["-" if command.startswith("P caret ") else
                        "" if command.startswith("P lines ") else
                        "0-0 " if command.startswith("P json ") else
                        "  -" if command.startswith("P diag ") else
                        "text=- mi=0 mw=0" for command in commands]
                if mode == "short":
                    rows.pop()
                elif mode == "empty":
                    rows = []
                elif mode == "extra":
                    rows.append("-")
                elif mode == "blank":
                    rows[0] = ""
                elif mode == "search":
                    rows[0] = "text=- mi=1 mw=0"
                elif mode == "mixed":
                    rows[0] = "text=61 mi=1 mw=2"
                elif mode == "many_search":
                    rows = [row.replace("mi=0", "mi=1") for row in rows]
                elif mode == "different":
                    rows[0] = "text=61 mi=0 mw=0"
                elif mode == "error_after_end":
                    rows.append("-")
                output = "".join(row + "\n" for row in rows)
                if mode == "unterminated":
                    output = output.removesuffix("\n")
                return subprocess.CompletedProcess(args, 7 if mode == "error_after_end" else 0, output, "")

            with patch.object(sys, "argv", argv), patch.object(subprocess, "run", side_effect=driver), contextlib.redirect_stdout(io.StringIO()) as output:
                with self.assertRaises(SystemExit) as stopped:
                    runpy.run_path(str(SCRIPT), run_name="__main__")
            return stopped.exception.code, output.getvalue()

    def test_complete_equal_outputs_allow_empty_line_change_answers(self):
        code, output = self.run_comparison()
        self.assertEqual(code, 0)
        self.assertIn("0 differ", output)

    def test_matching_incomplete_outputs_fail(self):
        for mode in ("short", "empty", "extra", "unterminated", "blank"):
            with self.subTest(mode=mode):
                code, output = self.run_comparison(mode, mode)
                self.assertNotEqual(code, 0)
                self.assertNotIn("0 differ", output)

    def test_one_side_incomplete_fails(self):
        for swift, rust in (("short", "complete"), ("complete", "short")):
            with self.subTest(swift=swift, rust=rust):
                code, _ = self.run_comparison(swift, rust)
                self.assertNotEqual(code, 0)

    def test_nonzero_driver_exit_after_last_command_is_reported(self):
        code, output = self.run_comparison(swift_mode="error_after_end")
        self.assertIn("stopped with 7", code)
        self.assertIn("<after the last command>", code)
        self.assertNotIn("0 differ", output)

    def test_nonsearch_difference_still_fails(self):
        code, _ = self.run_comparison(rust_mode="different")
        self.assertEqual(code, 1)

    def test_search_difference_keeps_existing_policy(self):
        code, output = self.run_comparison(rust_mode="search")
        self.assertEqual(code, 0)
        self.assertIn("search matches: 1 steps differ", output)
        self.assertNotIn("\nstep ", output)
        code, output = self.run_comparison(rust_mode="search", strict=True)
        self.assertEqual(code, 1)
        self.assertIn("\nstep 1: S loom ", output)
        self.assertIn("  swift mi=0\n  rust  mi=1", output)

    def test_mixed_strict_difference_prints_both_kinds_once(self):
        code, output = self.run_comparison(rust_mode="mixed", strict=True)
        self.assertEqual(code, 1)
        self.assertEqual(output.count("\nstep 1: "), 1)
        for pair in ("text=-\n  rust  text=61", "mi=0\n  rust  mi=1", "mw=0\n  rust  mw=2"):
            self.assertIn("  swift " + pair, output)

    def test_strict_search_examples_are_bounded(self):
        code, output = self.run_comparison(rust_mode="many_search", strict=True, steps=11)
        self.assertEqual(code, 1)
        self.assertIn("search matches: 12 steps differ", output)
        self.assertEqual(output.count("\nstep "), 8)
        self.assertIn("\nstep 8: ", output)
        self.assertNotIn("\nstep 9: ", output)


if __name__ == "__main__":
    unittest.main()
