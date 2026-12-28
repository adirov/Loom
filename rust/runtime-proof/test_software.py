import contextlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import check_software as check


class SoftwareScreens(unittest.TestCase):
    def test_scopes_keep_modules_and_named_scenarios_out_of_page_totals(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "screen.mock.json").write_text('{"scenarios":{"default":{},"large":{"width":800}}}')
            paths = [root / "screen.loom", root / "other.loom", root / "generated/fuzz-1.loom"]
            with patch.object(check, "ROOT", root), patch.object(check, "local", return_value=paths):
                groups = check.inputs(None, root)
            self.assertEqual([[name for name, _, _ in group] for group in groups.values()],
                             [["screen"], ["screen@large"], ["other"]])

    def test_scenario_preserves_named_inputs_across_looks(self):
        with tempfile.TemporaryDirectory() as temp:
            bundle = Path(temp)
            mock = bundle / "page.mock.json"
            original = dict(width=230, state={"count": 7}, direction="rtl", theme="dark")
            mock.write_text(json.dumps(dict(scenarios=dict(large=original))))
            for theme, direction in check.LOOKS:
                check.configure(bundle, theme, direction, "large")
                scenarios = json.loads(mock.read_bytes())["scenarios"]
                self.assertEqual(scenarios["large"], original)
                self.assertEqual(scenarios["software"], dict(original, theme=theme, direction=direction))

    def test_selects_generated_gallery_and_mocked_screens_only_once(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            generated = root / "generated"
            generated.mkdir()
            (generated / "chat.mock.json").touch()
            (root / "screen.mock.loom").touch()
            paths = [generated / "gallery/layout/page.loom", generated / "fuzz-1.loom",
                     generated / "chat.loom", generated / "kit.loom",
                     root / "screen.loom", root / "module.loom"]
            with patch.object(check, "ROOT", root), patch.object(check, "local", return_value=paths):
                pages, others = check.screens(None, root)
                names = [name for name, _, _ in pages]
            self.assertEqual(names, ["gallery/layout", "layout/chat", "screen"])
            self.assertEqual([name for name, _, _ in others], ["layout/kit", "module"])

    def test_keeps_default_state_and_dimensions(self):
        with tempfile.TemporaryDirectory() as temp:
            bundle = Path(temp)
            mock = bundle / "page.mock.json"
            defaults = dict(state={"count": 7}, width=31, height=20, direction="rtl")
            mock.write_text(json.dumps(dict(scenarios=dict(default=defaults))))
            for theme, direction in check.LOOKS:
                check.configure(bundle, theme, direction)
                scenarios = json.loads(mock.read_bytes())["scenarios"]
                self.assertEqual(scenarios["default"], defaults)
                self.assertEqual(scenarios["software"], dict(theme=theme, direction=direction))

    def test_loom_mock_has_one_override(self):
        with tempfile.TemporaryDirectory() as temp:
            bundle = Path(temp)
            mock = bundle / "page.mock.loom"
            mock.write_text('scenario "default" { state(count: 2) }')
            for theme, direction in check.LOOKS:
                check.configure(bundle, theme, direction)
                self.assertEqual(mock.read_text().count('scenario "software"'), 1)
                self.assertIn(f'theme("{theme}") direction("{direction}")', mock.read_text())

    def test_counts_stopped_pages_before_frames_and_lists_wrong_first(self):
        equal = check.Drawn(4, 3, 0, 0, 0, 0, "00000000", "00000000")
        wrong = check.Drawn(8, 6, 2, 255, 7, 5, "ff0000ff", "00ff00ff")
        rows = {"aaa": ["paint: glass"] * 6,
                "bbb": ["paint: vector"] + [equal] * 5,
                "zzz": [wrong, "paint: vector"] + [equal] * 4}
        with contextlib.redirect_stdout(io.StringIO()) as output:
            check.report(rows)
        report = output.getvalue()
        self.assertTrue(report.startswith("Different pages zzz"))
        self.assertIn("1 never drawn, 2 partial", report)
        self.assertIn("10/18 frames drawn, 1 different, 2/156 pixels changed", report)
        self.assertIn("| R1 | paint: vector | 2 | 2 |", report)
        self.assertIn("| R2 | paint: glass | 1 | 6 |", report)
        self.assertIn("| zzz | 2/255 | R1 |", report)
        self.assertLess(report.index("| zzz | 2/255"), report.index("| aaa |"))

    def test_counts_missing_pictures_together_and_keeps_each_name(self):
        rows = {"first": ["resources: picture photo:7: Resource"] * 6,
                "second": ["resources: picture icon.quote: Resource"] * 6,
                "third": ["paint: color emoji"] * 6}
        with contextlib.redirect_stdout(io.StringIO()) as output:
            check.report(rows)
        report = output.getvalue()
        self.assertIn("| R1 | resources: missing picture | 2 | 12 |", report)
        self.assertIn("| first | R1", report)
        self.assertIn("| second | R1", report)
        self.assertIn("first — photo:7", report)
        self.assertIn("second — icon.quote", report)
        self.assertIn("0/18 frames drawn, no pixels compared.", report)
        self.assertNotIn("0/0 pixels changed", report)


if __name__ == "__main__":
    unittest.main()
