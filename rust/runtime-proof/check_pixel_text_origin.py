import gzip
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from pixels import compare, page


INK = '''import text

func origin(value) {
    let font = ["size": 200]
    let line = first(text.lines(value, font, 1024))
    let box = text.ink(value, font) ?? line.ink
    return [(256 - box[2]) / 2 - box[0], (256 - box[3]) / 2 - box[1] - line.baseline]
}

ZStack {
    let glyph = "🌻"
    let at = origin(glyph)
    ZStack(alignment: .topLeading) {
        Text(spans: [["text": glyph]]).font(size: 200).lineLimit(1).pixelSnap(false).offset(x: at[0], y: at[1])
    }.frame(width: 256, height: 256)
}
'''


def check(swift, native):
    fractional_text(swift, native)
    right_to_left_text(swift, native)
    render(swift, native, INK)
    render(swift, native, '''ZStack {
    Rect().fill("#ffffff").frame(width: 160, height: 120)
    HStack { Text("first"); Text("next") }
        .frame(width: 120, height: 40).replicate(count: 3, rotation: 30, delay: 0.1)
}
''')


def prepare(swift, source):
    bundle, hosts = source.parent / "bundle", source.parent / "hosts"
    subprocess.run([swift, "prepare", source, bundle], check=True)
    hosts.touch()
    return bundle, hosts, subprocess.check_output([swift, "project", bundle, hosts])


def fractional_text(swift, native):
    with tempfile.TemporaryDirectory() as directory:
        source = Path(directory) / "fractional.loom"
        source.write_text('''ZStack {
    Text("Hello, Loom! Привет, мир! مرحبا שלום").font(size: 13).textAlign(.center)
        .pixelSnap(false).offset(x: 0.375, y: 0.625).frame(width: 128)
}.frame(width: 160, height: 80).background("surface")
''', encoding="utf-8")
        source.with_suffix(".mock.json").write_text(json.dumps(dict(
            width=160, height=80, theme="light", scenarios={"night": {"theme": "dark"}})))
        equal(swift, native, source, "fractional text")


def right_to_left_text(swift, native):
    with tempfile.TemporaryDirectory() as directory:
        source = Path(directory) / "right-to-left.loom"
        source.write_text('''ZStack(alignment: .topLeading) {
    HStack {
        VStack(alignment: .leading) { Text("Design Team").font(size: 14, weight: "medium").lineLimit(1) }.frame(width: 162)
    }.padding(leading: 44, trailing: 14).frame(width: 220, height: 40)
        .glass(radius: 20, shadow: false, border: true).margin(leading: 62, top: 5)
}.frame(width: 650, height: 50)
''')
        source.with_suffix(".mock.json").write_text(json.dumps(dict(width=650, height=50, direction="rtl")))
        equal(swift, native, source, "right-to-left text")


def equal(swift, native, source, name):
    bundle, hosts, events = prepare(swift, source)
    steps = int((bundle / "steps").read_text())
    env = dict(os.environ, LOOM_CAPTURE_RETAIN_RESOURCES="1")
    for scale in (1.25, 1.5, 2.5):
        left = subprocess.check_output([swift, "pixels", bundle, str(scale)], env=env, timeout=60)
        right = subprocess.check_output([native, bundle, hosts, str(scale)], input=events, env=env, timeout=60)
        result = compare(io.BytesIO(left), io.BytesIO(right), steps, scale, [])
        if result["status"] != "equal" or result["nonuniformFrames"] != steps:
            raise ValueError(f"{scale}x {name}: {result}")


def render(swift, native, body):
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        source = root / "ink-origin.loom"
        source.write_text(body)
        bundle, _, events = prepare(swift, source)
        (root / "steps.gz").write_bytes(gzip.compress(events))
        row = dict(recorded=True, page=str(source), bundle=str(bundle), projection=str(root))
        result = page(row, swift, native, 60, root)
        if result["status"] != "equal" or not all(result[str(scale)]["nonuniformFrames"] for scale in (1, 2)):
            raise ValueError(json.dumps(result))


if __name__ == "__main__":
    check(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
