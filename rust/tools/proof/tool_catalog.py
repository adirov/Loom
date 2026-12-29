import argparse
import json
from pathlib import Path
import subprocess


def schema(tool):
    return {"name": tool["name"], "description": tool["description"], "input_schema": {
        "type": "object", "required": tool["required"],
        "properties": {key: {"type": kind, "description": desc}
                       for key, kind, desc in tool["parameters"]},
    }}


if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("swift")
    path=Path(__file__).resolve().parent.parent/"resources"/"agent.json"
    expected=json.loads(path.read_text(encoding="utf-8").replace("{exampleScreenID}", "app.settings"))
    tools=json.loads(subprocess.check_output([p.parse_args().swift, "tools"]))
    actual=[{key: tool[key] for key in ("name", "description", "input_schema")} for tool in tools]
    if actual != [schema(tool) for tool in expected]:
        raise SystemExit("The host schemas differ from the Rust agent catalog")
