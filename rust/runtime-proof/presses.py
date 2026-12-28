"""Plays the presses of the PAGES in LoomDesktop and writes down what the Swift engine did.

python3 -B rust/runtime-proof/presses.py dist/LoomDesktop dist/loom-runtime-record

A line is an event, what the handlers added to the log, the view that looks pressed and the view that looks pointed at.
The program says only what a page holds after its last step, so every event is played from the start of its script.
"""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import json
import os
import struct
import subprocess
import sys
import tempfile
import zlib

FIXTURES = Path(__file__).resolve().parents[1] / "runtime/tests/fixtures"
PAGES = ("presses", "press-fields", "press-held", "press-layers", "press-gone", "press-bars")
LOOKS = {(0, 255, 0): "pressed", (255, 0, 0): "pointed"}
INNER = {(255, 255, 0): "pressed", (0, 0, 255): "pointed"}


def options(event):
    name, *numbers = event.split(" ")
    if name == "wait":
        return ["--wait", numbers[0]]
    if name == "again":
        return ["--select", ",".join(numbers)]
    x, y = numbers[:2]
    if name == "wheel":
        return ["--scroll", f"{x},{y},0,{numbers[2]}"]
    return [{"move": "--hover", "down": "--mouse-down", "drag": "--mouse-drag", "up": "--mouse-up"}[name], f"{x},{y}"]


def pixels(path):
    data = path.read_bytes()
    at, packed, width, channels = 8, b"", 0, 4
    while at < len(data):
        size, kind = struct.unpack(">I4s", data[at:at + 8])
        body = data[at + 8:at + 8 + size]
        if kind == b"IHDR":
            width, _, depth, color = struct.unpack(">IIBB", body[:10])
            channels = {2: 3, 6: 4}[color]
            assert depth == 8 and body[12] == 0, path
        elif kind == b"IDAT":
            packed += body
        at += 12 + size
    raw, stride = zlib.decompress(packed), width * channels
    rows, before = [], bytes(stride)
    for start in range(0, len(raw), stride + 1):
        way, row = raw[start], bytearray(raw[start + 1:start + 1 + stride])
        for i in range(stride):
            left, up = row[i - channels] if i >= channels else 0, before[i]
            corner = before[i - channels] if i >= channels else 0
            if way == 1:
                row[i] = row[i] + left & 255
            elif way == 2:
                row[i] = row[i] + up & 255
            elif way == 3:
                row[i] = row[i] + (left + up >> 1) & 255
            elif way == 4:
                guess = left + up - corner
                near = min((left, up, corner), key=lambda one: abs(guess - one))
                row[i] = row[i] + near & 255
        rows.append(bytes(row))
        before = row
    return lambda x, y: tuple(rows[y][x * channels:x * channels + 3])


def answer(program, page, steps):
    with tempfile.TemporaryDirectory() as temp:
        picture, tree = Path(temp) / "shot.png", Path(temp) / "tree.json"
        command = [program, FIXTURES / f"{page}.loom", "--size", "300x300", "--scale", "1", *steps, "--shot", picture, "--tree", tree]
        subprocess.run(command, check=True, stdout=subprocess.DEVNULL)
        views = {view["id"]: view for view in json.loads(tree.read_text(encoding="utf-8")) if "id" in view}
        color = pixels(picture)
    looks = dict(pressed="-", pointed="-")
    for name, view in views.items():
        x, y, wide, high = view["frame"]
        if name.startswith("line-"):
            _, top, _, height = views["list"]["frame"]
            y, high = max(y, top), min(y + high, top + height) - max(y, top)
        look = (INNER if name.startswith("inner") else LOOKS).get(color(int(x + wide / 2), int(y + high / 2))) if high > 1 else None
        if look:
            looks[look] = name
    return views["log"].get("text", ""), looks["pressed"], looks["pointed"]


def scripts(recording):
    if not recording.startswith("# "):
        raise ValueError("Recording must start with a case header")
    for block in recording[2:].split("\n# "):
        name, _, body = block.partition("\n")
        if not name.strip():
            raise ValueError("Missing recording case name")
        events = [line.partition(" |")[0] for line in body.splitlines()]
        if not events or any(not event.strip() for event in events):
            raise ValueError(f"Missing event in case {name!r}")
        yield name, events


def record(program, recorder, page):
    path = FIXTURES / f"{page}-swift.txt"
    played = list(scripts(path.read_text(encoding="utf-8")))
    with tempfile.TemporaryDirectory() as temp:
        bundle = Path(temp) / "page"
        subprocess.run([recorder, "prepare", FIXTURES / f"{page}.loom", bundle], check=True)
        compiled = (bundle / "page.loomb").read_bytes().hex() + "\n"
    with ThreadPoolExecutor(os.cpu_count()) as pool:
        steps = [[sum(map(options, events[:count + 1]), []) for count in range(len(events))] for _, events in played]
        answers = [list(pool.map(lambda one: answer(program, page, one), every)) for every in steps]
    lines = []
    for (name, events), every in zip(played, answers):
        lines.append(f"# {name}")
        known = ""
        for event, (log, pressed, pointed) in zip(events, every):
            assert log.startswith(known), (name, event, known, log)
            lines.append(f"{event} |{log[len(known):]} | {pressed} | {pointed}")
            known = log
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    (FIXTURES / f"{page}.txt").write_text(compiled, encoding="utf-8")


if __name__ == "__main__":
    for page in PAGES:
        record(*(Path(argument).resolve() for argument in sys.argv[1:3]), page)
