from pathlib import Path
import subprocess
import sys
import tempfile

from pixels import page, visible
from replay import prepare

STRIP = '''ScrollView(.horizontal) {
        HStack(spacing: 0) {
            for ink in ["#cc3300", "#339900", "#0066cc", "#cc9900", "#663399"] key ink {
                Rect().fill(ink).frame(width: 80, height: 20)
            }
        }
    }.frame(width: 160, height: 20)'''

PAGES = dict(
    leaving='''state leaving = false
on leave() { leaving = true }
VStack(spacing: 0) {
    ''' + STRIP + '''
}.frame(width: 160, height: 60).background("#ffffff")
    .opacity(leaving ? 0 : 1).keyframes(opacity: leaving ? [1, 0.5, 0] : [], duration: 0.4)
''',
    clipped='''ZStack(alignment: .topLeading) {
    ZStack(alignment: .topLeading) {
        ''' + STRIP + '''.margin(top: 30)
    }.frame(width: 160, height: 20).clip()
    ''' + STRIP + '''
}.frame(width: 160, height: 60).background("#ffffff")
''',
)


def check(swift, native):
    failures = {}
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        for index, (name, text) in enumerate(PAGES.items()):
            source = root / f"{name}.loom"
            source.write_text(text)
            source.with_suffix(".mock.json").write_text('{"width": 160, "height": 60}')
            bundle = root / f"bundles/{index}"
            subprocess.run([swift, "prepare", source, bundle], check=True)
            row = dict(page=str(source), recorded=True, bundle=str(bundle))
            folder = root / f"projection/{index}"
            folder.mkdir(parents=True)
            prepare(swift, row, folder, root / "telegram/profile")
            result = page(row, swift, native, 60, root)
            if result["status"] != "equal" or not visible(result):
                failures[name] = result
    if failures:
        raise ValueError(failures)


if __name__ == "__main__":
    check(*(Path(argument).resolve() for argument in sys.argv[1:]))
