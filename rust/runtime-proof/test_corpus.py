import json
import subprocess
import tempfile
import unittest
from io import StringIO
from pathlib import Path
from unittest.mock import patch

from corpus import main, prepare_fixture, telegram, uses_telegram


class StateComparison(unittest.TestCase):
    def test_requires_a_complete_report_and_both_processes_to_succeed(self):
        cases = [
            ("4/4 state steps match", 4, 0, 0, 4, 0),
            ("1/4 state steps match", 4, 0, 0, 1, 1),
            ("4/5 state steps match", 4, 0, 0, 4, 1),
            ("3/3 state steps match", 4, 0, 0, 3, 1),
            ("0/0 state steps match", 0, 0, 0, 0, 1),
            ("", 4, 0, 0, 0, 1),
            ("unrelated output", 4, 0, 0, 0, 1),
            ("4/4 state steps match", 4, 1, 0, 4, 1),
            ("4/4 state steps match", 4, 0, 1, 4, 1),
        ]
        for summary, expected, swift, rust, matched, failed in cases:
            with self.subTest(summary=summary, swift=swift, rust=rust), tempfile.TemporaryDirectory() as folder:
                root = Path(folder)
                bundle = root / "proof/smoke/bundles/0"
                bundle.mkdir(parents=True)
                (bundle / "steps").write_text(str(expected))
                checked = subprocess.CompletedProcess([], rust, summary.encode(), b"")
                compared = subprocess.CompletedProcess([], 0, b"", b"")
                with patch("corpus.OUT", root), patch("corpus.smoke", return_value=[root / "page.loom"]), \
                        patch("corpus.prepare_fixture"), patch("corpus.subprocess.Popen") as reference, \
                        patch("corpus.subprocess.run", side_effect=[checked, compared]), \
                        patch("sys.argv", ["corpus.py", "smoke", "--rust-session", "session"]), \
                        patch("sys.stdout", new_callable=StringIO) as output:
                    reference.return_value.__enter__.return_value.wait.return_value = swift
                    self.assertEqual(main(), failed)
                    self.assertIn(f"{matched} of {expected} Rust state steps match, {failed} incomplete", output.getvalue())


class GalleryProfile(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.profile = self.root / "telegram/profile"
        self.profile.mkdir(parents=True)
        self.page = self.root / "generated/gallery/demo/page.loom"
        self.bundle = self.root / "bundles/1"
        self.bundle.mkdir(parents=True)

    def test_replay_uses_the_host_that_supplied_the_missing_component(self):
        for symbol in (b"library ui", b"view Switch"):
            failure = subprocess.CalledProcessError(1, [], stderr=b"1:8: unknown " + symbol)
            env = {}
            with patch("corpus.subprocess.run", side_effect=[failure, None]) as run:
                prepare_fixture("recorder", self.page, self.bundle, env, self.root)
                self.assertEqual(run.call_count, 2)
            self.assertEqual(env["LOOM_PROOF_PROFILE"], str(self.profile))
            self.assertTrue(uses_telegram(self.page, self.bundle, self.profile))
            with patch("corpus.subprocess.run") as run:
                prepare_fixture("recorder", self.page, self.bundle, {}, self.root)
                self.assertEqual(run.call_count, 1)
            self.assertFalse(uses_telegram(self.page, self.bundle, self.profile))

    def test_compiler_errors_still_stop_recording(self):
        missing = subprocess.CalledProcessError(1, [], stderr=b"1:8: unknown library ui")
        invalid = subprocess.CalledProcessError(1, [], stderr=b"4:2: unknown name a")
        for source, errors in [(self.page, [invalid]), (self.page, [missing, invalid]),
                               (self.root / "other.loom", [missing])]:
            with patch("corpus.subprocess.run", side_effect=errors) as run:
                with self.assertRaises(subprocess.CalledProcessError) as raised:
                    prepare_fixture("recorder", source, self.bundle, {}, self.root)
                self.assertIs(raised.exception, errors[-1])
                self.assertEqual(run.call_count, len(errors))
            self.assertFalse(uses_telegram(source, self.bundle, self.profile))


class TelegramProfileEncoding(unittest.TestCase):
    def test_profile_preserves_utf8_with_non_utf8_defaults(self):
        text = "\u041f\u0440\u0438\u0432\u0435\u0442 \u4f60\u597d \U0001f600 \U0001f680 \u0401"
        with tempfile.TemporaryDirectory() as scratch:
            root = Path(scratch)
            repo = root / "repo"
            resources = repo / "packages/LoomTelegram/Sources/LoomTelegram/Resources"
            (resources / "families").mkdir(parents=True)
            (resources / "modules").mkdir()
            strings = repo / "Telegram-Mac/en.lproj/Localizable.strings"
            strings.parent.mkdir(parents=True)
            strings.write_bytes(text.encode("utf-16"))
            (resources / "TelegramLibraries.json").write_text(json.dumps([{
                "name": "test", "functions": [{"name": "label", "description": text}],
            }], ensure_ascii=False), encoding="utf-8")
            (resources / "contracts.json").write_text(json.dumps({"contracts": {
                "Label": {"base": "Text", "parameters": [f'text = "{text}"']},
            }}, ensure_ascii=False), encoding="utf-8")
            (resources / "prelude.loom").write_text(f'component Title() {{ Text("{text}") }}', encoding="utf-8")
            (resources / "families/labels.loom").write_text(f'component Family() {{ Text("{text}") }}', encoding="utf-8")
            module = resources / "modules/label.loom"
            module.write_bytes(text.encode("utf-8"))
            page = repo / "packages/Example/Sources/Example/Loom/page.loom"
            page.parent.mkdir(parents=True)
            page.write_bytes(f'Text("{text}")'.encode("utf-8"))
            read_text, write_text = Path.read_text, Path.write_text
            for fallback in ("cp1251", "cp1252"):
                def read(path, encoding=None, **kwargs):
                    return read_text(path, encoding=encoding or fallback, **kwargs)

                def write(path, data, encoding=None, **kwargs):
                    return write_text(path, data, encoding=encoding or fallback, **kwargs)

                with self.subTest(fallback=fallback), patch.object(Path, "read_text", read), patch.object(Path, "write_text", write):
                    destination = root / fallback
                    pages = telegram(repo, destination)
                    profile = destination / "profile"
                    self.assertEqual(json.loads((profile / "library-0.json").read_text(encoding="utf-8"))["functions"][0]["description"], text)
                    self.assertEqual(json.loads((profile / "profile.json").read_text(encoding="utf-8"))["libraries"], ["library-0.json"])
                    prelude = (profile / "prelude.loom").read_text(encoding="utf-8")
                    self.assertIn(f'component Title() {{ Text("{text}") }}', prelude)
                    self.assertIn(f'component Label(text = "{text}")', prelude)
                    self.assertIn(f'component Family() {{ Text("{text}") }}', prelude)
                    self.assertEqual((profile / "Localizable.strings").read_bytes(), strings.read_bytes())
                    self.assertEqual((profile / "modules/label.loom").read_bytes(), module.read_bytes())
                    self.assertEqual([p.read_bytes() for p in pages], [page.read_bytes()])
