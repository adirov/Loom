import contextlib
import io
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch


class EditorPreviewTests(unittest.TestCase):
    def compare(self, name, swift, rust):
        script = Path(__file__).with_name(name + ".py")
        with tempfile.TemporaryDirectory() as out:
            def driver(args, stdin, stdout, check):
                self.assertTrue(check)
                count = len(stdin.readlines())
                mode = swift if Path(args[0]).name.startswith("swift-") else rust
                replies = ["one\u2028line"] * count
                if mode == "short":
                    replies.pop()
                elif mode == "extra":
                    replies.append("extra")
                elif mode == "blank":
                    replies[0] = " "
                elif mode == "different":
                    replies[0] = "different"
                text = "".join(reply + "\n" for reply in replies)
                if mode == "unterminated":
                    text = text[:-1]
                stdout.write("" if mode == "empty" else text)
                return subprocess.CompletedProcess(args, 0)

            argv = [str(script), out, "--built", "--cases", "3"]
            with (
                patch.object(sys, "argv", argv),
                patch.object(sys, "path", [str(script.parent), *sys.path]),
                patch.object(subprocess, "run", side_effect=driver),
                contextlib.redirect_stdout(io.StringIO()) as output,
                self.assertRaises(SystemExit) as stopped,
            ):
                runpy.run_path(str(script), run_name="__main__")
            return stopped.exception.code, output.getvalue(), (Path(out) / "commands.txt").read_bytes().count(b"\n")

    def test_one_complete_reply_per_command(self):
        for name in ("editor_window", "preview"):
            with self.subTest(name=name):
                code, output, count = self.compare(name, "complete", "complete")
                self.assertEqual(code, 0)
                self.assertIn(f"{count} commands, {count} answers: 0 differ", output)
                code, output, _ = self.compare(name, "complete", "different")
                self.assertEqual(code, 1)
                self.assertIn("1 differ", output)

    def test_matching_incomplete_replies_and_one_sided_truncation_fail(self):
        for name in ("editor_window", "preview"):
            for mode in ("short", "extra", "empty", "blank", "unterminated"):
                with self.subTest(name=name, mode=mode):
                    code, output, _ = self.compare(name, mode, mode)
                    self.assertNotEqual(code, 0)
                    self.assertNotIn("0 differ", output)
            self.assertNotEqual(self.compare(name, "complete", "short")[0], 0)
            self.assertNotEqual(self.compare(name, "short", "complete")[0], 0)


if __name__ == "__main__":
    unittest.main()
