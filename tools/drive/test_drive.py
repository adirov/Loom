import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import drive


class DriverTests(unittest.TestCase):
    def test_roles_and_inherited_disabled(self):
        rows = drive.controls([
            dict(depth=0, kind="vstack", disabled=True, visible=True, path="@0"),
            dict(depth=1, kind="button", tappable=True, visible=True, path="@0.0"),
            dict(depth=2, kind="text", text='Save\n"test"', visible=True, path="@0.0.0"),
        ])
        button = drive.resolve(rows, dict(role="button", text='Save\n"test"'))
        self.assertTrue(button["disabled"])
        output = list(drive.summary(rows))
        self.assertEqual(len(output), 1)
        self.assertNotIn("frame", output[0])
        self.assertEqual(len(drive.describe(output[0]).splitlines()), 1)
        self.assertNotIn("actions", output[0])
        malicious = dict(output[0], role="button\nOther", text="one\u2028two")
        self.assertEqual(len(drive.describe(malicious).splitlines()), 1)

    def test_ambiguous_target(self):
        row = dict(id="save", visible=True, path="@0")
        with self.assertRaisesRegex(ValueError, "ambiguous"):
            drive.resolve([row, row], "save")
        with self.assertRaisesRegex(ValueError, "outside"):
            drive.resolve([dict(row, visible=False, offscreen=True)], "save")

    def test_insets_of_stacked_rows(self):
        rows = [dict(depth=0, path="@0", kind="vstack")]
        for i, inset in enumerate([25, 14, 14]):
            rows.append(dict(id=str(i), depth=1, kind="zstack", frame=[0, 40*i, 400, 40], visible=True))
            rows.append(dict(depth=2, kind="text", text="Title", frame=[inset, 40*i, 90, 20], visible=True))
        self.assertIn("11 pt left", next(drive.row_insets(rows))["detail"])
        rows[2]["frame"][0] = 14
        self.assertFalse(list(drive.row_insets(rows)))

    def test_optional_geometry(self):
        row = dict(id="save", path="@0", kind="button", depth=0, text="Go", frame=[1, 2, 3, 4], visible=True)
        self.assertEqual(next(drive.summary(drive.controls([row]), True))["frame"], row["frame"])


class DesktopTests(unittest.TestCase):
    def run_page(self, source, *steps, error=None, state=None):
        with tempfile.TemporaryDirectory() as folder:
            file = Path(folder) / "test.loom"
            file.write_text(source, encoding="utf-8")
            result = subprocess.run([sys.executable, "-B", drive.__file__, str(file), "--json", "--steps", json.dumps(steps),
                                     "--state", json.dumps(state or {})], capture_output=True, encoding="utf-8", timeout=100)
        if error:
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(error, result.stderr)
        else:
            self.assertEqual(result.returncode, 0, result.stderr)
            return json.loads(result.stdout)

    def test_mock(self):
        report = self.run_page('''
state name = ""
state selected = 0
state flag = false
VStack {
    TextField("Name", text: $name).id("name")
    Segments(titles: ["One", "Two"], binding: $selected).id("tabs")
    Toggle(isOn: $flag).id("flag")
    Button("Save") { emit("saved", name) }.id("save")
}
''', {"type": ["name", "A"]}, {"choose": ["tabs", 1]}, {"toggle": "flag"},
            {"press": {"role": "button", "text": "Save"}}, {"waitFor": "name"})
        self.assertEqual(len(report["steps"]), 5)
        for step, slot in zip(report["steps"], ("name", "selected", "flag")):
            self.assertIn({"changed": [slot]}, step["effects"])
        self.assertIn({"events": ["saved"]}, report["steps"][3]["effects"])

    def test_rejection(self):
        page = 'Button("Go") { emit("go") }.id("go").disabled(true)'
        self.run_page(page, {"press": "go"}, error="disabled")
        self.run_page(page, state={"absent": 3}, error="unknown scenario state slot absent")
        self.run_page('ZStack { Button("Under") { emit("bad") }.id("under")\nButton("Above") { emit("ok") }.id("over") }',
                      {"press": "under"}, error="covered")

    def test_wait_and_scroll_both_ways(self):
        page = r'''state ticks = 0
ScrollView {
    VStack {
        if ticks == 1 { Text("Ready").id("ready") }
        for it in [1,2,3,4,5,6,7,8,9,10] key it {
            Button("Row \(it)") { emit("select", it) }.frame(height: 100).id("item-\(it)")
        }
    }
}.id("list").grow().onAppear { after(0.15) { ticks = 1 } }
'''
        self.run_page(page, {"press": "item-10"}, error="outside")
        report = self.run_page(page, {"waitFor": "ready"}, {"scrollTo": "item-10"}, {"press": "item-10"},
                               {"scrollTo": "item-1"}, {"press": "item-1"})
        self.assertIn({"changed": ["ticks"]}, report["steps"][0]["effects"])
        for index in (2, 4):
            self.assertIn({"events": ["select"]}, report["steps"][index]["effects"])

    def test_reorder(self):
        report = self.run_page(r'''
state items = [1, 2, 3]
ScrollView {
    List {
        for it in items key it {
            Text("Row \(it)").frame(height: 30).fillWidth().id("row-\(it)")
        }.onMove { emit("moved", from, to) }
    }
}.id("list").grow()
''', {"drag": ["row-1", "row-2"]})
        self.assertIn({"events": ["moved"]}, report["steps"][0]["effects"])


if __name__ == "__main__":
    unittest.main()
