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
        source = root / "answers.loom"
        source.write_text('''import api
import effects
import text
import theme
state part = 0
state clock = 0 from api.clock(width > 0)
state width = 0 from api.width(part)
state ink = [0, 0, 0, 1] from theme.components(.accent)
state scale = 1 from theme.scale()
on change(name) { if name == "width" { api.report(width) } }
on next() { part += 1 }
on fly() { effects.fly("sticker:7", "from", "to", ["duration": 0.2, "then": "next"]) }
VStack(spacing: 4) {
    Rect().fill(ink[2] > 0.5 ? "#339900" : "#cc3300").frame(width: width, height: text.size("A", 13)[1]).id("from")
    Rect().fill("#0000ff").frame(width: 20 * scale + clock, height: 10).id("to")
}.frame(width: 160, height: 60)
''')
        source.with_suffix(".libraries.json").write_text(json.dumps(dict(
            name="api", summary="API", functions=[
                dict(name=name, parameters=["value"], optional=0, kind=kind, access="public", summary=name)
                for name, kind in (("api.width", "source"), ("api.clock", "source"), ("api.report", "action"))])))
        source.with_suffix(".mock.json").write_text(json.dumps(dict(
            width=160, height=60, libraries={"api.width": 40, "api.clock": 5},
            actions=[dict(handle="next"), dict(handle="fly"), dict(advance=100), dict(advance=200), dict(handle="next")])))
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
