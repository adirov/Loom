from pathlib import Path
import subprocess
import sys
import tempfile

from pixels import page, visible
from replay import prepare


def check(swift, native):
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        source = root / "pager.loom"
        source.write_text('''state shown = 0
Pager(selection: shown) {
    for ink in ["#cc3300", "#339900", "#0066cc"] key ink {
        ZStack { Rect().fill(ink).frame(width: 120, height: 40) }.fillWidth().fillHeight()
    }
}.frame(width: 160, height: 60)
''')
        source.with_suffix(".mock.json").write_text('{"width": 160, "height": 60}')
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
