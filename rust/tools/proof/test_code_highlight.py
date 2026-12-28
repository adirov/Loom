import builtins
import contextlib
import io
from pathlib import Path
import runpy
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch


SCRIPT = Path(__file__).with_name("code_highlight.py")


class HighlightProofTests(unittest.TestCase):
    def compare(self, swift_mode="complete", rust_mode="complete", scripts=1, default_encoding="utf-8"):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            proof = root / "rust/tools/proof"
            proof.mkdir(parents=True)
            script = proof / SCRIPT.name
            shutil.copyfile(SCRIPT, script)
            sample = proof / "code_editor.py"
            shutil.copyfile(SCRIPT.with_name("code_editor.py"), sample)
            out = root / "result"
            argv = [str(script), str(out), "--built", "--random-scripts", str(scripts)]
            open_file = builtins.open
            io_open = io.open

            def simulate_default(opener):
                def opening(file, mode="r", *args, **kwargs):
                    if file == sample and "b" not in mode:
                        if len(args) >= 2:
                            if args[1] is None:
                                args = (*args[:1], default_encoding, *args[2:])
                        elif not kwargs.get("encoding"):
                            kwargs["encoding"] = default_encoding
                    return opener(file, mode, *args, **kwargs)
                return opening

            def driver(args, **kwargs):
                mode = swift_mode if Path(args[0]).name == "swift-highlight" else rust_mode
                commands = kwargs["stdin"].read().splitlines()
                replies = []
                for command in commands:
                    if command.startswith("S "):
                        replies.append("A 0 0 0 hash | 0 hash")
                    else:
                        replies.extend(("C 0 0 0 hash -", "F 0 0 0 hash", "W 0 hash 0 hash 0"))
                if mode == "short":
                    replies.pop()
                elif mode == "empty":
                    replies = []
                elif mode == "extra":
                    replies.append("W 0 hash 0 hash 0")
                elif mode == "wrong_order":
                    replies[1], replies[2] = replies[2], replies[1]
                elif mode == "blank":
                    replies[0] = ""
                elif mode == "no_payload":
                    replies[0] = "A "
                elif mode == "different":
                    replies[0] = "A 0 1 0 hash | 0 hash"
                text = "".join(reply + "\n" for reply in replies)
                if mode == "unterminated":
                    text = text.removesuffix("\n")
                kwargs["stdout"].write(text)
                return subprocess.CompletedProcess(args, 0)

            with patch.object(sys, "argv", argv), patch.object(builtins, "open", simulate_default(open_file)), patch.object(io, "open", simulate_default(io_open)), patch.object(subprocess, "run", side_effect=driver), contextlib.redirect_stdout(io.StringIO()) as output:
                with self.assertRaises(SystemExit) as stopped:
                    runpy.run_path(str(script), run_name="__main__")
            commands = out / "commands.txt"
            return stopped.exception.code, output.getvalue(), commands.read_bytes() if commands.exists() else b""

    def test_same_unicode_corpus_under_utf8_and_cp1251_defaults(self):
        utf8 = self.compare(default_encoding="utf-8")
        cp1251 = self.compare(default_encoding="cp1251")
        self.assertEqual(utf8[0], 0)
        self.assertEqual(cp1251[0], 0)
        self.assertEqual(utf8[2], cp1251[2])
        first = bytes.fromhex(utf8[2].splitlines()[0].split()[-1].decode("ascii")).decode("utf-8")
        self.assertIn("漢字", first)
        self.assertIn("👩‍👩‍👧", first)
        self.assertIn("שלום", first)

    def test_matching_incomplete_streams_are_not_proof(self):
        for mode in ("short", "empty", "extra", "unterminated"):
            with self.subTest(mode=mode):
                code, output, _ = self.compare(mode, mode)
                self.assertNotEqual(code, 0)
                self.assertNotIn("0 differ", output)

    def test_matching_wrong_rows_are_not_proof(self):
        for mode in ("wrong_order", "blank", "no_payload"):
            with self.subTest(mode=mode):
                code, output, _ = self.compare(mode, mode)
                self.assertNotEqual(code, 0)
                self.assertNotIn("0 differ", output)

    def test_one_sided_truncation_fails(self):
        for swift, rust in (("short", "complete"), ("complete", "short")):
            with self.subTest(swift=swift, rust=rust):
                code, _, _ = self.compare(swift, rust)
                self.assertNotEqual(code, 0)

    def test_real_differences_still_fail(self):
        code, output, _ = self.compare(rust_mode="different")
        self.assertEqual(code, 1)
        self.assertIn("1 differ", output)

    def test_empty_corpus_fails(self):
        code, output, _ = self.compare(scripts=0)
        self.assertNotEqual(code, 0)
        self.assertNotIn("0 differ", output)


if __name__ == "__main__":
    unittest.main()
