from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import random
import struct
import subprocess
import sys
import tempfile

from picture_catalog import picture_key
from pixels import page
from replay import prepare

SCALES = (1, 1.25, 1.5, 2)
PICTURES = {"small": (16, 16, False), "large": (64, 64, False), "clear": (61, 40, True)}
CHANGES = {
    "larger": ".scale(1.3)",
    "smaller": ".scale(0.4)",
    "turned": ".rotation(20)",
    "turned and smaller": ".rotation(20).scale(0.5)",
    "mirrored": ".scale(x: -1, y: 1)",
    "wider": ".scale(x: 1.5, y: 1)",
}
VIEWS = {
    "a box": 'Rect().fill("#3366cc").border("#cc3366", width: 2).cornerRadius(9).opacity(0.6).frame(width: 53, height: 41)',
    "a word": 'Text("Zoom").size(18).color("#003366")',
}


def packed(width, height, clear):
    values = random.Random(width * 1000 + height)
    data = bytearray(struct.pack("<4sIId", b"LPIB", width, height, 1))
    for _ in range(width * height):
        alpha = values.choice((255, 128, 0)) if clear else 255
        data += bytes(values.randint(0, alpha) for _ in range(3)) + bytes([alpha])
    return data


def views():
    for sampling in ("linear", "nearest", "trilinear"):
        for name in PICTURES:
            image = f'Image("{name}").sampling("{sampling}").frame(width: 53, height: 41)'
            yield f"{sampling}, {name}, blurred", image + ".blur(3)"
            for change, modifiers in CHANGES.items():
                yield f"{sampling}, {name}, {change}", image + modifiers
                yield f"{sampling}, {name} in a group, {change}", f"VStack {{ {image} }}{modifiers}"
    for name, view in VIEWS.items():
        for change, modifiers in CHANGES.items():
            yield f"{name}, {change}", view + modifiers


def replay(swift, native, view):
    with tempfile.TemporaryDirectory() as temp:
        return compare(swift, native, view, Path(temp))


def compare(swift, native, view, root):
    source = root / "zoomed.loom"
    source.write_text(f'ZStack {{ Rect().fill("#ffffff").frame(width: 240, height: 200) {view} }}.frame(width: 240, height: 200)\n')
    source.with_suffix(".mock.json").write_text(json.dumps(dict(width=240, height=200, actions=[{"advance": 50}])))
    bundle = root / "0"
    subprocess.run([swift, "prepare", source, bundle], check=True)
    row = dict(bundle=str(bundle), page=str(source), recorded=True)
    folder = root / "projection/0"
    folder.mkdir(parents=True)
    prepare(swift, row, folder, root / "telegram/profile")
    return page(row, swift, native, 60, root, scales=SCALES)


def check(swift, native):
    failed, pages = [], list(views())
    with tempfile.TemporaryDirectory() as shared:
        for theme in ("day", "night"):
            folder = Path(shared, theme)
            folder.mkdir()
            for name, shape in PICTURES.items():
                (folder / picture_key(dict(name=name))).write_bytes(packed(*shape))
        os.environ["LOOM_PROOF_PICTURE_CATALOG"] = shared
        with ThreadPoolExecutor(4) as pool:
            results = list(pool.map(lambda each: replay(swift, native, each[1]), pages))
    for (name, _), result in zip(pages, results):
        for scale in SCALES:
            frame = result[str(scale)]
            if frame["status"] != "equal" or not frame.get("nonuniformFrames"):
                failed.append(f"{name} at {scale}x: {frame}")
    if failed:
        raise ValueError("\n".join(failed))
    print(f"{len(pages)} pages equal at {', '.join(map(str, SCALES))}")


if __name__ == "__main__":
    check(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
