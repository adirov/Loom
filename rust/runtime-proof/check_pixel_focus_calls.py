import json
from pathlib import Path
import subprocess
import sys
import tempfile

from pixels import page, visible
from replay import prepare


def check(swift, native):
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        source = root / "focus.loom"
        source.write_text('''import api
state name = ""
on send() { api.save(1) }
VStack(spacing: 4) {
    Rect().fill(focusedField == "name" ? "#cc6633" : "#003399").frame(width: 60, height: 20)
    TextField("Name", text: $name).id("name").frame(width: 140, height: 24)
}.frame(width: 160, height: 60)
''')
        source.with_suffix(".libraries.json").write_text(json.dumps(dict(
            name="api", summary="API", functions=[dict(
                name="api.save", parameters=["id"], optional=0, kind="action",
                access="public", summary="Save")])))
        source.with_suffix(".mock.json").write_text(json.dumps(dict(
            width=160, height=60, libraries={"api.save": 1})))
        source.with_suffix(".test.loom").write_text('''test "a field takes the focus after a call" {
    handle("send")
    focus("name")
    expectCall("api.save", count: 1)
    expect(focusedField == "name")
}
''')
        bundle = root / "bundles/0"
        subprocess.run([swift, "prepare", source, bundle], check=True)
        row = dict(page=str(source), recorded=True, bundle=str(bundle))
        folder = root / "projection/0"
        folder.mkdir(parents=True)
        prepare(swift, row, folder, root / "telegram/profile")
        result = page(row, swift, native, 60, root)
        if result["status"] != "equal" or not visible(result):
            raise ValueError(result)


if __name__ == "__main__":
    check(*(Path(argument).resolve() for argument in sys.argv[1:]))
