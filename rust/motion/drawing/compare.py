import gzip
import os
import re
import random
import struct
import shutil
import subprocess
import sys
from pathlib import Path

here = Path(__file__).resolve().parent
crate = here.parent
sources = crate.parents[1] / "Sources"
out = Path(sys.argv[1]).resolve()
out.mkdir(parents=True, exist_ok=True)
def source(path):
    if path == "LoomCore/SwipeMotion.swift":
        text = subprocess.check_output(["git", "show", f"9821549fe3e049309e1ea16ecc552427d45d9340:Sources/{path}"], cwd=crate, text=True)
    else:
        text = (sources / path).read_text()
    return re.sub(r"^import Loom\w+\n", "", text, flags=re.M)

def declaration(path, start):
    text = source(path).split(start, 1)[1]
    return start + text.split("\n}", 1)[0] + "\n}\n"

reference = out / "main.swift"
rate = next(line for line in source("LoomCore/SwipeRun.swift").splitlines() if "static let frameRate =" in line)
reference.write_text("import Foundation\n#if canImport(CoreGraphics)\nimport CoreGraphics\n#endif\n" +
    declaration("LoomCore/MetalGlassControls.swift", "public struct MetalGlassSpring:") +
    source("LoomCore/SwipeMotion.swift") + "\nenum LoomSwipeRun {\n" + rate + "\n}\n" +
    source("LoomUI/Portable/PixelStepTrack.swift") + source("LoomUI/Portable/SwipeScene.swift") + (here / "swipe.swift.in").read_text())
swift = out / "swift-drawing"
command = ["swiftc", "-O", "-whole-module-optimization", reference, "-o", swift]
if os.getenv("FW_LANE"):
    sys.path.insert(0, str(Path(shutil.which("fw")).resolve().parent))
    from fwlib import build, slots
    build.heavy(slots.current(), command, "drawing-reference", cwd=out)
else:
    subprocess.run(command, check=True)
subprocess.run(["cargo", "build", "--offline", "--release", "-j", "5", "--example", "swipe_drawing", "--target-dir", out / "rust"], cwd=crate, check=True)
with gzip.open(here / "swipe.txt.gz") as recording:
    swift_rows = recording.read().splitlines()
rust_rows = subprocess.check_output([out / "rust/release/examples/swipe_drawing"]).splitlines()
from itertools import zip_longest
for line, (a,b) in enumerate(zip_longest(swift_rows, rust_rows),1):
    if a != b:
        sys.exit(f"row {line}: Swift {a}, Rust {b}")
print(f"{len(swift_rows)} identical rows for 96 swipe simulations")


def bits(v):
    return struct.pack(">d", v).hex()

rng = random.Random(4044)
controls = (0.2, 0.6, 0.45, 1.)
cases = [[], [0., 4096., 1., *controls], [0., 4097., 1., *controls]]
extremes = [-0., 0., float("inf"), float("-inf"), float("nan"), 2.**-1074,
            float.fromhex("0x1.fffffffffffffp+1023"), float(-2**63), float(2**63-1)]
for value in extremes:
    for index in range(7):
        case = [-1.5, 5.25, 2., *controls]
        case[index] = value
        cases.append(case)
for _ in range(512):
    start = rng.uniform(-1000, 1000)
    cases.append([start, start + rng.uniform(-30, 30), rng.choice([1., 1.5, 2., 3.]), *[rng.random() for _ in range(4)]])
data = ("\n".join(" ".join(map(bits,row)) for row in cases) + "\n").encode()
rows = [subprocess.check_output([runner,"--pixels"],input=data).splitlines() for runner in (swift, out/"rust/release/examples/swipe_drawing")]
for index,(expected,actual) in enumerate(zip_longest(*rows)):
    if expected != actual:
        for word,(a,b) in enumerate(zip_longest((expected or b"").split(),(actual or b"").split())):
            if a != b:
                sys.exit(f"pixel case {index} {cases[index]!r}, word {word}: Swift {a}, Rust {b}")
        sys.exit(f"missing pixel case {index}")
if len(rows[0]) != len(cases):
    sys.exit(f"expected {len(cases)} pixel-step replies, received {len(rows[0])}")
print(f"{len(rows[0])} pixel-step inputs identical")
