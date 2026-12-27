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
        source = root / "media.loom"
        source.write_text('''import api
import time
state part = 0.5
state since = nil
on start() { since = time.media() }
VStack(spacing: 4) {
    Slider(part).onChange { part = newValue; api.seek(newValue) }.id("bar").frame(width: 140, height: 24)
    Rect().fill(since == 0.25 ? "#339900" : "#cc3300").frame(width: 60, height: 20)
}.frame(width: 160, height: 60)
''')
        source.with_suffix(".libraries.json").write_text(json.dumps(dict(
            name="api", summary="API", functions=[dict(
                name="api.seek", parameters=["part"], optional=0, kind="action",
                access="public", summary="Seek")])))
        source.with_suffix(".mock.json").write_text(json.dumps(dict(
            width=160, height=60, libraries={"api.seek": 1})))
        source.with_suffix(".test.loom").write_text('''test "a page reads the media time after a key moved a slider" {
    focus("bar")
    key("right")
    expectCall("api.seek", count: 1)
    advance(250)
    handle("start")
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
