from pathlib import Path
import json
import subprocess
import sys
import tempfile

from pixels import page, visible
from replay import prepare

CARD = 'Rect().fill("#3366cc").frame(width: 120, height: 80)'


def tilted(options, extra="", body=CARD, name="tile", tail=""):
    return (f'ZStack {{ {body}.pointerTransform(reference: "{name}", {options}){tail} {extra} }}'
            f'.frame(width: 120, height: 80).id("{name}")')


def label(options):
    return f'Text("Title").color("#ffffff").pointerTransform(reference: "tile", {options})'


def pages():
    yield "pitch and yaw", tilted("pitch: 12, yaw: 12, perspective: 400", label("parallaxX: 4, parallaxY: 4"))
    yield "pitch and yaw without perspective", tilted("pitch: 20, yaw: -15")
    yield "scale and depth", tilted("yaw: 10, scale: 1.2, translateZ: 20, perspective: 300")
    yield "origin in a corner", tilted("pitch: 15, yaw: 15, perspective: 300, origin: [0, 0]")
    yield "anchor in a corner", tilted("pitch: 15, yaw: 20, scale: 1.1", tail=".anchor(.topLeading)")
    yield "anchor on an edge", tilted("pitch: 15, yaw: 20, perspective: 300", tail=".anchor(.leading)")
    yield "fit", tilted("pitch: 25, yaw: 30, perspective: 200, fit: true")
    yield "thickness and shift", tilted("yaw: 25, perspective: 300, thickness: 12, shift: true, fit: true")
    yield "shift opacity", tilted("yaw: 25, perspective: 300, thickness: 12, shift: true, shiftOpacity: 0.5")
    yield "rotate", tilted("pitch: 8, yaw: 8, perspective: 400, rotate: 20")
    yield "return spring", tilted("pitch: 12, yaw: 12, perspective: 400, returnSpring: 0.6")
    yield "raw", tilted("yaw: 12, perspective: 400, rotate: 15, parallaxX: 6, raw: true")
    yield "own bounds", ('Rect().fill("#33aa55").frame(width: 120, height: 80)'
                         '.pointerTransform(pitch: 15, yaw: 15, perspective: 300)')
    yield "tint horizontal", ('Rect().frame(width: 120, height: 80)'
                              '.pointerTransform(colors: ["#cc3333", "#ddbb33", "#33aa55", "#3366cc", "#9933cc"])')
    yield "tint vertical", ('Rect().frame(width: 120, height: 80)'
                            '.pointerTransform(colors: ["#cc3333", "#33aa55", "#3366cc"], colorAxis: 1, yaw: 10, perspective: 400)')
    yield "rounded and clipped", ("VStack(spacing: 0) { " + tilted("pitch: 12, yaw: 12, perspective: 400")
                                  + " }.cornerRadius(16).clip().shadow(radius: 4)")
    yield "with a shadow", tilted("pitch: 10, yaw: 10, perspective: 400", body=CARD + ".cornerRadius(10).shadow(radius: 4)")
    yield "two layers", tilted("pitch: 10, yaw: 10, perspective: 500",
                               'Rect().fill("#ddbb33").frame(width: 60, height: 30)'
                               '.pointerTransform(reference: "tile", pitch: 10, yaw: 10, perspective: 500, translateZ: 30)')


POINTS = [(60, 40), (10, 10), (110, 70), (5, 70), (118, 3), (60, 40)]
FAR = (400, 400)


def test():
    lines = ['test "pointer" {']
    for x, y in POINTS + [FAR]:
        lines.append(f"    hover({x}, {y})")
        lines += ["    advance(40)"] * 3
        lines.append("    advance(400)")
    lines.append("}")
    return "\n".join(lines) + "\n"


def check(swift, native):
    failed = []
    for name, body in pages():
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            source = root / "tilt.loom"
            source.write_text(f"VStack(spacing: 0) {{ {body} }}.frame(width: 160, height: 120)\n")
            source.with_suffix(".mock.json").write_text(json.dumps(dict(width=160, height=120)))
            source.with_suffix(".test.loom").write_text(test())
            bundle = root / "bundles/0"
            folder = root / "projection/0"
            folder.mkdir(parents=True)
            subprocess.run([swift, "prepare", source, bundle], check=True)
            row = dict(page=str(source), recorded=True, bundle=str(bundle))
            prepare(swift, row, folder, root / "telegram/profile")
            result = page(row, swift, native, 600, root)
            if result["status"] != "equal" or not visible(result):
                failed.append((name, result))
    if failed:
        raise ValueError(failed)


if __name__ == "__main__":
    check(*map(Path, sys.argv[1:]))
