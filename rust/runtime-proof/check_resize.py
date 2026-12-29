"""Compare the same live document across narrow, wide and restored host viewports."""
import base64
import gzip
import json
from pathlib import Path
import re
import struct
import subprocess
import sys
import tempfile

from replay import compare, host_environment, prepare

PAGE = '''state clicks = 0
on bump() { clicks = clicks + 1 }
HStack(spacing: 0) {
    Rect().frame(width: 40).fillHeight().id("rail")
    VStack(spacing: 0) {
        ViewThatFits {
            Text("Wide").frame(width: 250, height: 24).id("wide")
            Text("Compact").frame(width: 64, height: 24).id("compact")
        }
        Text("Counter: \\(clicks)").id("counter")
        Rect().fillWidth().grow().id("body")
    }.grow().fillHeight().clip()
}.fillWidth().fillHeight()
'''

FIXED = '''HStack(spacing: 0) {
    Rect().frame(width: 120, height: 160).id("leading")
    HStack(spacing: 0) {
        Rect().frame(width: 140, height: 120).id("middle")
        Rect().frame(width: 100, height: 120).id("end")
    }.frame(width: 240, height: 120).clip()
}.frame(width: 360, height: 160).clip()
'''

BOUND = '''meta widthState = "wide"
meta heightState = "tall"
state wide = 300
state tall = 500
state clicks = 0
on mark() { wide = 91; clicks = clicks + 1 }
Text("Viewport").id("label")
'''

WIDE, NARROW = (480, 270), (160, 360)


def resize(size):
    return dict(op="resize", width=size[0], height=size[1])


def encoded(s):
    return "s" + base64.b64encode(s.encode()).decode()


def dimensions(frame):
    return tuple(struct.unpack(">d", bytes.fromhex(v[1:]))[0] for v in frame[1:-1].split(","))


def record(swift, root, source, size, steps):
    page, bundle = root / "resize.loom", root / "bundle"
    page.write_text(source)
    page.with_suffix(".mock.json").write_text(json.dumps(dict(width=size[0], height=size[1])))
    subprocess.run([swift, "prepare", page, bundle], check=True)
    path = bundle / "script.json"
    plan = json.loads(path.read_text())
    script, = plan["scripts"]
    script["steps"] = steps
    path.write_text(json.dumps(plan))
    (bundle / "steps").write_text(str(1 + len(steps)))
    frames = [{} for _ in range(1 + len(steps))]
    for line in subprocess.check_output([swift, "record", bundle], text=True).splitlines():
        i, node, key, value = line.split("\t")
        frames[int(i)][node, key] = value
    return frames


def replay(swift, rust, root, count):
    bundle = root / "bundle"
    result = dict(page=str(root / "resize.loom"), bundle=str(bundle))
    prepare(swift, result, root, root / "telegram/profile")
    env = host_environment(swift, bundle, root)
    compare(rust, root, result, env)
    if not result["same"] or result["steps"] != count:
        raise ValueError(result)
    return env


def check_bound(swift, rust):
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        narrow = resize((160.5, 360.5))
        steps = [narrow, dict(op="handle", source="mark", args=0), narrow, resize((400, 700))]
        frames = record(swift, root, BOUND, (400, 700), steps)
        states = [[frame["state", encoded(key)] for key in ("wide", "tall", "clicks")] for frame in frames]
        expected = [(400, 700, 0), (160, 360, 0), (91, 360, 1), (91, 360, 1), (400, 700, 1)]
        if states != [[f"i{n}" for n in row] for row in expected]:
            raise ValueError(states)
        replay(swift, rust, root, len(frames))


def check_fixed(swift, rust):
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        sizes = [(360, 160), (190, 160), (190, 80), (360, 160)]
        frames = record(swift, root, FIXED, sizes[0], [resize(size) for size in sizes[1:]])
        painted = []
        for frame in frames:
            visible = {}
            for (path, key), value in frame.items():
                if key.startswith("display.") and value.startswith("[" + frame[path, "kind"] + ","):
                    _, clip = re.findall(r"\[([d0-9a-f,]+)\]", value)
                    visible[frame[path, "id"]] = dimensions("[" + clip + "]")
            painted.append(visible)
        for i, ((width, height), visible) in enumerate(zip(sizes, painted)):
            middle = visible.get(encoded("middle"))
            expected = (120, max(0, (height - 120) / 2), width - 120, min(height, 120))
            if (middle != expected or visible.get(encoded("leading")) != (0, 0, width, height)
                    or (encoded("end") in visible) != (width == 360)):
                raise ValueError(f"step {i}: clip or visibility did not follow the host: {visible}")
        replay(swift, rust, root, len(sizes))


def check(swift, rust):
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        bump = dict(op="handle", source="bump", args=0)
        frames = record(swift, root, PAGE, WIDE, [bump, resize(NARROW), bump, resize(WIDE), resize(NARROW)])
        for i, (frame, size, count) in enumerate(zip(
                frames, [WIDE, WIDE, NARROW, NARROW, WIDE, NARROW], [0, 1, 1, 2, 2, 2])):
            ids = {value: path for (path, key), value in frame.items() if key == "id"}
            narrow = size == NARROW
            def geometry(id_):
                return dimensions(frame[ids[encoded(id_)], "frame"])
            def painted(id_):
                return any(p == ids[encoded(id_)] and k.startswith("display.") for p, k in frame)
            if not (dimensions(frame["@0", "frame"])[2:] == size
                    and geometry("rail")[2:] == (40, size[1])
                    and geometry("body")[2] == size[0] - 40
                    and painted("wide") != narrow and painted("compact") == narrow
                    and frame["state", encoded("clicks")] == f"i{count}"):
                raise ValueError((i, size, geometry("rail"), geometry("body"), painted("wide"), painted("compact"),
                                  frame.get(("state", encoded("clicks")))))
        env = replay(swift, rust, root, len(frames))

        tape = root / "steps.gz"
        data = bytearray(gzip.decompress(tape.read_bytes()))
        pos = 0
        for _ in range(4):
            pos += 4 + struct.unpack_from("<I", data, pos)[0]
        length, = struct.unpack_from("<I", data, pos)
        start = pos + 4
        packet = data[start:start + length]
        before = b"\x04" + struct.pack("<d", NARROW[0])
        if packet.count(before) != 1:
            raise ValueError("missing resize dimension in recorded input")
        for after, channel, evidence in [
                (b"\x04" + struct.pack("<d", NARROW[0] + 1), "frame", "@0 frame"),
                (b"\x04" + struct.pack("<d", 0), "state", "viewport outside"),
                (b"\x04" + struct.pack("<d", float("nan")), "state", "viewport outside"),
                (b"\x03" + struct.pack("<q", NARROW[0]), "state", "resize expects two dimensions")]:
            data[start:start + length] = packet.replace(before, after)
            tape.write_bytes(gzip.compress(data))
            changed = dict(bundle=str(root / "bundle"))
            compare(rust, root, changed, env)
            if (changed["same"] or changed.get("step") != 2 or changed.get("channel") != channel
                    or evidence not in changed.get("issue", "")):
                raise ValueError(f"bad resize not rejected at its first affected step: {changed}")


if __name__ == "__main__":
    swift, rust = (Path(arg).resolve() for arg in sys.argv[1:])
    check(swift, rust)
    check_fixed(swift, rust)
    check_bound(swift, rust)
