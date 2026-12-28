import json
from pathlib import Path
import sys
import tempfile

from check_pixel_focus_calls import compare

MASK = "maskWidth: [10.3, 52.6], maskHeight: [10.3, 31.4], maskRadius: [5, 12]"
VIEW = 'Rect().fill("#cc6633").frame(width: 60, height: 40)'


def show(swift, native, body):
    with tempfile.TemporaryDirectory() as temp:
        source = Path(temp) / "mask.loom"
        source.write_text(f'''state played = false
on play() {{ played = true }}
ZStack {{
    {body}
}}.frame(width: 160, height: 80).background("#242424")
''')
        source.with_suffix(".mock.json").write_text(json.dumps(dict(
            width=160, height=80, actions=[{"advance": 700}, {"handle": {"name": "play"}},
                                          {"advance": 130}, {"advance": 170}, {"advance": 400}])))
        compare(swift, native, source)


def check(swift, native):
    for view, more in (
        (VIEW, ""),
        (VIEW, ", maskInvert: true"),
        (VIEW, ", maskX: [0, 7.7], maskY: [0, -3.3]"),
        (VIEW, ', maskCurve: "continuous"'),
        (VIEW + ".cornerRadius(9).clip()", ""),
        (VIEW + ".offset(x: 3.4, y: 2.7)", ""),
    ):
        show(swift, native, f"{view}.keyframes({MASK}{more}, duration: 0.5, restart: played)")
    mask = f".keyframes({MASK}, duration: 0.5)"
    card = '.frame(width: 60, height: 40).background("#cc6633")'
    child = 'if !played { Rect().fill("#ffffff").frame(width: 50, height: 36).transition("|fade/0.4") }'
    row = 'Rect().fill(i == 1 ? "#ffffff" : "#3366cc").frame(width: 60, height: 14).transition("|fade/0.4")'
    for body in (
        f'ZStack {{ {VIEW}{mask} Text("B").color("#ffffff").offset(x: 40) }}.opacity(0.5)',
        f"ZStack {{ {child} }}{card}{mask}",
        f"ZStack {{ {child} }}{card}.keyframes({MASK}, maskInvert: true, duration: 0.5)",
        f"ScrollView {{ List {{ for i in (played ? [0, 2, 3] : [0, 1, 2, 3]) key i {{ {row} }} }} }}{card}{mask}",
    ):
        show(swift, native, body)


if __name__ == "__main__":
    check(*map(Path, sys.argv[1:]))
