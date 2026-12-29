import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

PROOF = Path(__file__).with_name("tool_catalog.py")
CATALOG = PROOF.parent.parent / "resources" / "agent.json"


class ToolCatalogProofTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.directory = Path(temporary.name)
        (self.directory / "tools").write_text(
            "from pathlib import Path\nprint(Path('schemas.json').read_text(encoding='utf-8'))\n"
        )
        self.schemas = []
        for tool in json.loads(CATALOG.read_text(encoding="utf-8").replace("{exampleScreenID}", "app.settings")):
            props = {key: {"type": kind, "description": desc}
                     for key, kind, desc in sorted(tool["parameters"])}
            self.schemas.append({"name": tool["name"], "description": tool["description"],
                                 "input_schema": {"type": "object", "properties": props,
                                                  "required": tool["required"]}})

    def verify(self):
        fixture = self.directory / "schemas.json"
        fixture.write_text(json.dumps(self.schemas), encoding="utf-8")
        return subprocess.run([sys.executable, str(PROOF), sys.executable],
                              cwd=self.directory,
                              capture_output=True, text=True).returncode

    def test_matches_full_catalog(self):
        self.assertEqual(self.verify(), 0)

    def test_refuses_missing_tool(self):
        self.schemas.pop()
        self.assertNotEqual(self.verify(), 0)

    def test_refuses_changed_property_type(self):
        self.schemas[0]["input_schema"]["properties"]["topic"]["type"] = "integer"
        self.assertNotEqual(self.verify(), 0)

    def test_refuses_non_object_input_schema(self):
        self.schemas[0]["input_schema"]["type"] = "array"
        self.assertNotEqual(self.verify(), 0)

    def test_refuses_property_constraint_change(self):
        self.schemas[0]["input_schema"]["properties"]["topic"]["maxLength"] = 0
        self.assertNotEqual(self.verify(), 0)

    def test_property_order_is_not_part_of_json_schema(self):
        for tool in self.schemas:
            props = tool["input_schema"]["properties"]
            tool["input_schema"]["properties"] = dict(reversed(props.items()))
        self.assertEqual(self.verify(), 0)


if __name__ == "__main__":
    unittest.main()
