import io
import json
import runpy
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest.mock import patch

from first_causes import write_causes
from pixels import main, select_pages


def non_utf_default(codec):
    original = io.open

    def localized(file, mode="r", buffering=-1, encoding=None, errors=None,
                  newline=None, closefd=True, opener=None):
        if "b" not in mode and encoding in (None, "locale"):
            encoding = codec
        return original(file, mode, buffering, encoding, errors, newline, closefd, opener)

    return patch("io.open", localized)


class PixelReportTests(unittest.TestCase):
    page = "generated/\u0418\u043c\u044f \U0001f680.loom"
    label = "renderer failed"

    def test_pixel_command_writes_utf8_with_non_utf_default(self):
        for codec in ("cp1251", "cp1252"):
            for escaped in (True, False):
                with self.subTest(codec=codec, escaped=escaped), tempfile.TemporaryDirectory() as folder:
                    root = Path(folder)
                    swift, rust = root / "swift", root / "rust"
                    swift.touch()
                    rust.touch()
                    manifest, output = root / "manifest.jsonl", root / "pixels.jsonl"
                    row = dict(page=self.page, bundle=str(root / "bundle"), recorded=False, error=self.label)
                    manifest.write_text(json.dumps(row, ensure_ascii=escaped) + "\n", encoding="utf-8")
                    argv = ["pixels.py", str(manifest), str(swift), str(rust), str(output), "--no-swift-frames"]
                    with non_utf_default(codec), patch.object(sys, "argv", argv), redirect_stdout(io.StringIO()):
                        self.assertEqual(main(), 1)
                    self.assertIn(self.page.encode(), output.read_bytes())
                    self.assertEqual(json.loads(output.read_text(encoding="utf-8"))["page"], self.page)

    def test_first_cause_writer_preserves_unicode_examples(self):
        row = dict(page=self.page, bundle="bundle", status="unavailable", error=self.label)
        for codec in ("cp1251", "cp1252"):
            with self.subTest(codec=codec), tempfile.TemporaryDirectory() as folder:
                output = Path(folder) / "causes.tsv"
                with non_utf_default(codec):
                    write_causes([row], output)
                self.assertEqual(output.read_text(encoding="utf-8").splitlines(),
                                 ["cause\tpages\texamples", f"{self.label}\t1\t{self.page}"])

    def test_first_cause_command_and_replay_read_the_utf8_report(self):
        row = dict(page=self.page, bundle="bundle", status="unavailable", firstCause=self.label)
        for codec in ("cp1251", "cp1252"):
            with self.subTest(codec=codec), tempfile.TemporaryDirectory() as folder:
                root = Path(folder)
                report, output = root / "pixels.jsonl", root / "causes.tsv"
                report.write_text(json.dumps(row, ensure_ascii=False) + "\n", encoding="utf-8")
                argv = ["first_causes.py", str(report), str(output)]
                with non_utf_default(codec), patch.object(sys, "argv", argv):
                    runpy.run_path(str(Path(__file__).with_name("first_causes.py")), run_name="__main__")
                    current = dict(page=self.page, bundle="bundle", recorded=True)
                    self.assertEqual(select_pages([current], report, [self.label]), [current])
                self.assertEqual(output.read_text(encoding="utf-8").splitlines(),
                                 ["cause\tpages\texamples", f"{self.label}\t1\t{self.page}"])


    def run_tool(self, name, *args):
        argv = [name, *map(str, args)]
        with patch.object(sys, "argv", argv), redirect_stdout(io.StringIO()):
            runpy.run_path(str(Path(__file__).with_name(name)), run_name="__main__")

    def test_written_report_reaches_downstream_commands(self):
        for codec in ("cp1251", "cp1252"):
            with self.subTest(codec=codec), tempfile.TemporaryDirectory() as folder:
                root = Path(folder)
                swift, rust = root / "swift", root / "rust"
                swift.touch()
                rust.touch()
                manifest, report = root / "manifest.jsonl", root / "pixels.jsonl"
                row = dict(page=self.page, bundle=str(root / "bundle"), recorded=False, error=self.label)
                manifest.write_text(json.dumps(row) + "\n", encoding="utf-8")
                with non_utf_default(codec):
                    with self.assertRaises(SystemExit) as result:
                        self.run_tool("pixels.py", manifest, swift, rust, report, "--no-swift-frames")
                    self.assertEqual(result.exception.code, 1)
                    self.run_tool("hosted_samples.py", report, root / "pack", "--missing-pictures")
                    self.run_tool("pixel_content.py", manifest, report, swift, root / "content", "--reveal-taps")
                self.assertEqual(json.loads((root / "pack/page-keys.json").read_bytes()), {})
                self.assertEqual(json.loads((root / "content/drawing.jsonl").read_bytes()),
                                 dict(row, corpus=str(root.resolve())))
                self.assertIn(self.page.encode(), report.read_bytes())

    def test_named_picture_retains_its_unicode_key(self):
        for codec in ("cp1251", "cp1252"):
            with self.subTest(codec=codec), tempfile.TemporaryDirectory() as folder:
                root = Path(folder)
                report = root / "pixels.jsonl"
                name = "theme:\u0418\u043c\u044f \U0001f680"
                row = dict(page=self.page, status="unavailable",
                           **{"1": dict(status="unavailable", error=f"frame 6: picture {name}: Resource"),
                              "2": dict(status="unavailable", error=self.label)})
                report.write_text(json.dumps(row, ensure_ascii=False) + "\n", encoding="utf-8")
                with non_utf_default(codec):
                    self.run_tool("hosted_samples.py", report, root / "pack", "--missing-pictures")
                images = json.loads((root / "pack/page-keys.json").read_bytes())[self.page]["images"]
                self.assertEqual([(item["name"], item["mode"], item["scale"]) for item in images],
                                 [(name, "day", 1), (name, "night", 1)])
                for item in images:
                    self.assertTrue((root / "pack" / item["file"]).read_bytes().startswith(b"LPIB"))

    def test_content_reads_utf8_manifest_and_source(self):
        for codec in ("cp1251", "cp1252"):
            for escaped in (True, False):
                with self.subTest(codec=codec, escaped=escaped), tempfile.TemporaryDirectory() as folder:
                    root = Path(folder)
                    page = root / "page.loom"
                    page.write_text('Text("\u0418\u043c\u044f \U0001f680")\n', encoding="utf-8")
                    row = dict(page=str(page), bundle=str(root / "bundle"), recorded=True, note=self.page)
                    manifest, report = root / "manifest.jsonl", root / "pixels.jsonl"
                    manifest.write_text(json.dumps(row, ensure_ascii=escaped) + "\n", encoding="utf-8")
                    report.write_text(json.dumps(dict(row, status="equal", firstCause="uniform frames",
                                                       **{"1": dict(status="equal", nonuniformFrames=0),
                                                          "2": dict(status="equal", nonuniformFrames=0)})) + "\n",
                                      encoding="utf-8")
                    with non_utf_default(codec):
                        self.run_tool("pixel_content.py", manifest, report, root / "swift", root / "content")
                    self.assertEqual(json.loads((root / "content/content.json").read_bytes()), {})
                    self.assertEqual(json.loads((root / "content/drawing.jsonl").read_bytes()),
                                     dict(row, corpus=str(root.resolve())))


if __name__ == "__main__":
    unittest.main()
