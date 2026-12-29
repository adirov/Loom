import json
import os
from pathlib import Path
import shlex
import subprocess
import sys
import tempfile
import unittest

import record


@unittest.skipUnless(os.name == "posix", "uses executable stand-ins and POSIX process signals")
class RecordProofTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.fixtures = self.root / "fixtures"
        self.fixtures.mkdir()
        self.cases = list(record.cases(self.fixtures))

    def case(self, page="shapes", options=None):
        options = options or []
        return next(case for case in self.cases if case[:3] == (page, "none", options))

    def child(self, name, stdout="", stderr="", status=0, signal=False, body=None):
        child = self.root / name
        if body is None:
            body = f"printf '%s' {shlex.quote(stdout)}\n"
            body += f"printf '%s' {shlex.quote(stderr)} >&2\n"
            body += "kill -TERM $$\n" if signal else f"exit {status}\n"
        child.write_text("#!/bin/sh\n" + body, encoding="utf-8")
        child.chmod(0o755)
        return str(child)

    def judge(self, left, right, case=None):
        swift = self.child("swift", **left)
        rust = self.child("rust", **right)
        return record.judge(swift, rust, "", self.fixtures, case or self.case())

    def reply(self, **fields):
        return json.dumps({"frames": 1, "ms": 0, "tree": [{"kind": "rect", "id": "one"}], **fields},
                          separators=(",", ":"))

    def full(self, swift, rust, name):
        return subprocess.run([sys.executable, "-B", str(Path(record.__file__).resolve()),
                               "--work", str(self.root / name), "--swift", swift, "--rust", rust],
                              capture_output=True, text=True, timeout=60)

    def test_complete_cli_rejects_all_failed_recorders(self):
        for name, message in (("silent", ""), ("init", "cannot initialize recorder\n")):
            with self.subTest(name=name):
                a = self.child("swift-" + name, stderr=message, status=7)
                b = self.child("rust-" + name, stderr=message, status=7)
                result = self.full(a, b, name)
                self.assertEqual(result.returncode, 1, result.stdout[-800:] + result.stderr)
                self.assertIn("0 recorded frames", result.stdout)
                self.assertIn("No successful recording frames", result.stdout)
                self.assertIn("required recording failed; exit 7", result.stdout)
                self.assertNotIn("741/741 identical", result.stdout)

    def test_complete_cli_accepts_positive_replies_and_normalized_width_refusals(self):
        reply = self.reply()
        swift = self.child("swift-full", body=f"""case " $* " in
*' --width 0 '*) echo 'LoomDesktop: --width must be 1...4096' >&2; exit 1;;
esac
printf '%s' {shlex.quote(reply)}
""")
        rust = self.child("rust-full", body=f"""case " $* " in
*' --width 0 '*) echo 'Invalid width' >&2; exit 1;;
esac
printf '%s' {shlex.quote(reply)}
""")
        result = self.full(swift, rust, "good")
        self.assertEqual(result.returncode, 0, result.stdout[-800:] + result.stderr)
        self.assertIn("741/741 identical", result.stdout)
        self.assertIn("26 refusals compared by message; 715 recorded frames", result.stdout)

    def test_known_baselines_cannot_both_refuse(self):
        for page in ("shapes", "words", "mocks"):
            case = self.case(page)
            with self.subTest(page=page):
                failure = {"status": 7, "stderr": "cannot initialize recorder"}
                _, same, replied, outputs, _ = self.judge(failure, failure, case)
                self.assertFalse(same)
                self.assertFalse(replied)
                self.assertIn("required recording failed", outputs[0])
                valid = {"stdout": self.reply()}
                self.assertTrue(self.judge(valid, valid, case)[1])
                zero = {"stdout": self.reply(frames=0)}
                self.assertFalse(self.judge(valid, zero, case)[1])

    def test_silent_exits_and_signal_terminations_are_not_matching_refusals(self):
        case = self.case(options=["--width", "0"])
        for failure in ({"status": 7}, {"status": 1, "stderr": " \n"},
                        {"signal": True, "stderr": "same message\n"}):
            with self.subTest(failure=failure):
                _, same, replied, outputs, _ = self.judge(failure, failure, case)
                self.assertFalse(same)
                self.assertFalse(replied)
                self.assertIn("invalid or different refusal", outputs[0])

    def test_empty_and_malformed_success_reports_fail_without_exception(self):
        samples = ["", "{", "[]", "{}", self.reply(frames=0), self.reply(frames=True),
                   self.reply(frames=-1), self.reply(tree={}), self.reply(tree=[{}])]
        for page in ("shapes", "words"):
            for text in samples:
                with self.subTest(page=page, text=text):
                    bad = {"stdout": text}
                    _, same, replied, outputs, _ = self.judge(bad, bad, self.case(page))
                    self.assertFalse(same)
                    self.assertFalse(replied)
                    self.assertIn("recording", outputs[0])
        valid = {"stdout": self.reply()}
        self.assertFalse(self.judge(valid, {"stdout": "not JSON"})[1])

    def test_valid_exact_and_projected_parity_remains_strict(self):
        swift = {"stdout": self.reply(state={"n": 0}), "stderr": "Swift warning"}
        rust = {"stdout": self.reply(ms=12, state={"n": 0}), "stderr": "Rust warning"}
        self.assertTrue(self.judge(swift, rust)[1])
        self.assertFalse(self.judge(swift, {"stdout": self.reply(state={"n": 1})})[1])

        case = self.case("words")
        a = {"stdout": self.reply(tree=[{"kind": "textField", "text": "a", "frame": [0, 0, 20, 12], "tappable": True}])}
        b = {"stdout": self.reply(ms=5, tree=[{"kind": "textField", "text": "a", "frame": [0, 0, 40, 16], "tappable": False}])}
        self.assertTrue(self.judge(a, b, case)[1])
        changed = {"stdout": self.reply(tree=[{"kind": "textField", "text": "b"}])}
        self.assertFalse(self.judge(a, changed, case)[1])

    def test_intended_refusal_normalization_and_mismatch(self):
        case = self.case(options=["--width", "0"])
        a = {"status": 1, "stderr": "LoomDesktop: --width must be 1...4096\n"}
        b = {"status": 2, "stderr": "Invalid width\n"}
        _, same, replied, _, _ = self.judge(a, b, case)
        self.assertTrue(same)
        self.assertFalse(replied)
        self.assertFalse(self.judge(a, {"status": 2, "stderr": "Different error"}, case)[1])


if __name__ == "__main__":
    unittest.main()
