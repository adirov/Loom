import json
from pathlib import Path
import sys
import tempfile
from unittest.mock import patch

from check_pixel_focus_calls import compare
from sample_pictures import landscape


def check_badges(swift, native):
    for theme, background in (("light", "#FFFFFF"), ("dark", "#242424")):
        for direction in ("ltr", "rtl"):
            with tempfile.TemporaryDirectory() as temp:
                source = Path(temp) / "badges.loom"
                source.write_text(f'''state items = [
    ["id": "a", "count": 1, "color": "#00000000", "badge": [["text": "33%", "weight": "medium"], "  ", ["text": "1.2 GB", "weight": "bold", "color": "#FF3B30"]]],
    ["id": "b", "count": 1, "color": "#00000000", "badge": [["text": "33%", "weight": "medium"], "  ", ["text": "900 MB", "weight": "bold", "color": "#2481CC", "size": 16]]],
    ["id": "c", "count": 1, "color": "#00000000"]
]
ZStack {{
    Rect().fill("{background}").frame(width: 300, height: 200)
    PieChart(items, text: "").lineWidth(0).color(.text).tint("{background}").frame(width: 300, height: 200)
}}
''')
                source.with_suffix(".mock.json").write_text(json.dumps(dict(
                    width=300, height=200, theme=theme, direction=direction)))
                source.with_suffix(".test.loom").write_text('''test "A pie badge follows the hovered sector" {
    hover(172, 160)
    advance(50)
    advance(900)
    hover(117, 44)
    advance(900)
    hover(150, 100)
    advance(50)
    advance(900)
}
''')
                compare(swift, native, source)


def check(swift, native):
    check_badges(swift, native)
    with tempfile.TemporaryDirectory() as temp:
        source = Path(temp) / "pie.loom"
        source.write_text('''state shown = ["two"]
Chart(type: .pie, series: [["id": "one", "values": [1, 3, 4]], ["id": "two", "values": [6, 5, 1]]], visible: shown)
''')
        source.with_suffix(".mock.json").write_text(json.dumps(dict(
            width=280, height=270, scenarios={"both": {"state": {"shown": ["one", "two"]}}})))
        compare(swift, native, source)
    with tempfile.TemporaryDirectory() as temp, patch.dict("os.environ", LOOM_PROOF_PICTURE_CATALOG=temp):
        for scale in (1, 2):
            for mode in ("day", "night"):
                folder = Path(temp) / "bundles/0" / str(scale) / mode
                folder.mkdir(parents=True)
                (folder / b"star".hex()).write_bytes(landscape("star", mode, scale))
        source = Path(temp) / "particles.loom"
        source.write_text('''state items = [
    ["id": "a", "count": 50, "color": "#FF3B30", "particle": "star"],
    ["id": "b", "count": 30, "color": "#34C759"],
    ["id": "c", "count": 20, "color": "#007AFF"]
]
PieChart(items, text: "1.2 GB").borderColor(.background).lineWidth(1).color(.text).tint(.white).frame(width: 300, height: 200)
''')
        source.with_suffix(".mock.json").write_text(json.dumps(dict(width=300, height=200)))
        compare(swift, native, source)


if __name__ == "__main__":
    check(*map(Path, sys.argv[1:]))
