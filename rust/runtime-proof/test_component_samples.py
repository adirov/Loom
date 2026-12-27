import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from component_samples import record


class ComponentSamples(unittest.TestCase):
    def test_host_imports_the_selected_module_and_preserves_the_original_bundle(self):
        with tempfile.TemporaryDirectory() as scratch:
            root = Path(scratch)
            folder = root / "Devkit/desktop/fixtures"
            folder.mkdir(parents=True)
            source = folder / "row.loom"
            source.write_text('import "./body.loom"\ncomponent Row() { Body() }')
            (folder / "body.loom").write_text('component Body() { Text("Row") }')
            host = root / "sample.loom"
            host.write_text('import "./row.loom"\nRow()')
            bundle = root / "bundles/15"
            bundle.mkdir(parents=True)
            original = bundle / "page.loomb"
            original.write_bytes(b"original")
            row = dict(page=str(source), bundle=str(bundle), recorded=True, corpus=str(root))

            def compile_host(swift, page, target, env, base):
                self.assertEqual(page.read_text(), host.read_text())
                self.assertEqual((page.parent / source.name).read_bytes(), source.read_bytes())
                self.assertTrue((page.parent / "body.loom").exists())
                self.assertEqual(env["LOOM_PROOF_PROFILE"], str(root / "telegram/profile"))
                self.assertNotEqual(target, bundle)
                target.mkdir(parents=True)

            with patch("component_samples.prepare_fixture", side_effect=compile_host) as compile, \
                    patch("component_samples.prepare") as project:
                result = record(row, host, "swift", root / "samples")
                compile.assert_called_once()
                project.assert_called_once()
                self.assertEqual(result["page"], str(source))
                self.assertEqual(Path(result["bundle"]), root / "samples/bundles/15")
                self.assertEqual(original.read_bytes(), b"original")
                host.write_text('import "./body.loom"\nBody()')
                with self.assertRaises(ValueError):
                    record(row, host, "swift", root / "other")

    def test_host_palette_keeps_every_script_and_rejects_token_replacement(self):
        with tempfile.TemporaryDirectory() as scratch:
            root = Path(scratch)
            source = root / "caret.loom"
            source.write_text('Rect().fill("cursor")')
            host = root / "caret.tokens.json"
            host.write_text('{"cursor":"accent"}')
            bundle = root / "bundles/9"
            bundle.mkdir(parents=True)
            (bundle / "script.json").write_text("original")
            (bundle / "page.loomb").write_bytes(b"clear")
            row = dict(page=str(source), bundle=str(bundle), corpus=str(root), recorded=True)

            def compile_host(swift, page, target, env, base):
                self.assertEqual(page.read_text(), 'meta tokens = ["cursor": "accent"]\n' + source.read_text())
                target.mkdir(parents=True)
                (target / "page.loomb").write_bytes(b"colored")

            with patch("component_samples.prepare_fixture", side_effect=compile_host), \
                    patch("component_samples.prepare"):
                result = record(row, host, "swift", root / "samples")
                saved = Path(result["bundle"])
                self.assertEqual((saved / "script.json").read_text(), "original")
                self.assertEqual((saved / "page.loomb").read_bytes(), b"colored")
                self.assertEqual((bundle / "page.loomb").read_bytes(), b"clear")
                source.write_text('meta tokens = ["cursor": "white"]\nRect().fill("cursor")')
                with self.assertRaises(ValueError):
                    record(row, host, "swift", root / "other")
