import json
from pathlib import Path
import subprocess
import sys
import tempfile

from pixels import page
from replay import prepare

CONTAINERS = {
    "a card without a fill": '.contentTransition("flip")',
    "a rounded card": '.contentTransition("flip").cornerRadius(12)',
    "a filled card": '.contentTransition("flip").background("#dddddd").cornerRadius(12)',
    "a moved card": '.contentTransition("flip").offset(x: 9, y: 4)',
    "a larger card": '.contentTransition("flip").scale(1.2)',
    "a fade": '.contentTransition("fade")',
    "a push": '.contentTransition("pushFromLeft")',
}
TEXTS = {
    "a text": "",
    "a half transparent text": ".opacity(0.5)",
    "a larger half transparent text": ".opacity(0.5).scale(1.4)",
}


def check_live_child(swift, native):
    replay_swap(swift, native, "a child that stays when a clipped card flips", '''state shown = true
on swap() { shown = !shown }

ZStack(alignment: .topLeading) {
    if shown { Rect().fill("#cc6633").frame(width: 8, height: 8).margin(leading: 16, top: 8) }
    VStack {
        Rect().fill("#087cff").frame(width: shown ? 60 : 113, height: 28).cornerRadius(14)
    }.frame(width: 160, height: 80).pixelCenter("round")
}.frame(width: 160, height: 80).background("#ffffff").cornerRadius(12, curve: "continuous").clip().hardEdges().contentTransition("flipOrFade")
''', scales=(1.5,))


def check(swift, native):
    check_live_child(swift, native)
    replay_swap(swift, native, "a text that gains a transition", '''state shown = true
on swap() { shown = !shown }

ZStack(alignment: .topLeading) {
    Rect().fill("#ffffff").frame(width: 160, height: 80)
    Text(shown ? "Starts tomorrow" : "1").frame(width: shown ? 140 : 12, height: 20).contentTransition(shown ? "" : "push")
}
''')
    for name, style in CONTAINERS.items():
        replay_swap(swift, native, name, f'''state shown = true
on swap() {{ shown = !shown }}

ZStack {{
    Rect().fill("#ffffff").frame(width: 160, height: 80)
    ZStack {{
        if shown {{
            Rect().fill("#cc6633").frame(width: 60, height: 40)
        }} else {{
            Rect().fill("#003399").frame(width: 40, height: 24)
        }}
    }}.frame(width: 90, height: 50){style}
}}.frame(width: 160, height: 80)
''')
    for name, style in TEXTS.items():
        for transition in ("push", "opacity"):
            replay_swap(swift, native, f"{name}, {transition}", f'''state shown = true
on swap() {{ shown = !shown }}

ZStack {{
    Rect().fill("#ffffff").frame(width: 160, height: 80)
    Text(shown ? "Hello" : "World").font(size: 17).contentTransition("{transition}"){style}
}}.frame(width: 160, height: 80)
''')


def replay_swap(swift, native, name, body, scales=(1, 2)):
    swap = {"handle": {"name": "swap", "args": []}}
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        source = root / "swap.loom"
        source.write_text(body)
        source.with_suffix(".mock.json").write_text(json.dumps(dict(
            width=160, height=80,
            actions=[{"advance": 300}, swap, {"advance": 50}, {"advance": 60}, swap,
                     {"advance": 60}, {"advance": 90}, {"advance": 150}, {"advance": 200}])))
        bundle = root / "0"
        subprocess.run([swift, "prepare", source, bundle], check=True)
        row = dict(bundle=str(bundle), page=str(source), recorded=True)
        folder = root / "projection/0"
        folder.mkdir(parents=True)
        prepare(swift, row, folder, root / "telegram/profile")
        results = page(row, swift, native, 60, root, scales=scales)
        for scale in map(str, scales):
            frame = results[scale]
            if frame["status"] != "equal" or frame["nonuniformFrames"] != frame["steps"] or frame["steps"] < 10:
                raise ValueError(f"{name} at {scale}x: {frame}")


if __name__ == "__main__":
    check(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
