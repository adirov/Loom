import argparse
import itertools
import math
import os
import random
import shutil
import statistics
import struct
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "bridge"))
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools"))
import swift_bridge
from bench_time import measure_bytes

here = Path(__file__).resolve().parent
crate = here.parent
loom = crate.parents[1]
parser = argparse.ArgumentParser()
parser.add_argument("out", type=Path)
parser.add_argument("--cases", type=int, default=20000)
parser.add_argument("--built", action="store_true")
parser.add_argument("--bench", action="store_true")
parser.add_argument("--swift", action="store_true")
parser.add_argument("--reference", type=Path)
parser.add_argument("--candidate", type=Path)
args = parser.parse_args()
if (args.reference or args.candidate) and not args.built:
    parser.error("custom program paths require --built")
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
swift = args.reference.resolve() if args.reference else out / "flight-swift"
rust = args.candidate.resolve() if args.candidate else out / "target/release/examples/flight"

def compile_swift():
    scratch = out / "swift"
    build = scratch / "release"
    env = dict(os.environ, LOOM_PORTABLE="1")
    subprocess.run(["swift", "build", "-c", "release", "-j", "5", "--disable-sandbox",
                    "--scratch-path", scratch, "--target", "LoomNavigation"], cwd=loom, env=env, check=True)
    modules = ["LoomGeometry", "LoomCoreAnimation", "LoomCore", "LoomWireBytes", "LoomLayoutPlans", "LoomSIMD", "LoomPortableSIMD", "LoomGame", "LoomBridge"]
    objects = [o for m in modules for o in sorted((build / (m + ".build")).glob("*.o"))]
    sources = sorted((loom / "Sources/LoomNavigation/Portable").glob("*.swift"))
    includes = build / "Modules"
    products = scratch / "out/Products/Release"
    if (products / "LoomGeometry.o").exists():
        includes = products
        objects = [products / (m + ".o") for m in modules]
    for bundle in includes.glob("*LoomLayoutPlans.bundle"):
        shutil.copytree(bundle, out / bundle.name, dirs_exist_ok=True)
    shutil.copyfile(here / "reference.swift.in", out / "main.swift")
    subprocess.run(["swiftc", "-O", "-whole-module-optimization", "-package-name", "loom", "-DLOOM_PORTABLE",
                    "-I", includes, *swift_bridge.include(out / "target"), *sources, out / "main.swift", *objects,
                    *swift_bridge.library(out / "target"), "-o", swift], cwd=out, check=True)

if args.swift:
    compile_swift()
    sys.exit()
if not args.built:
    if os.getenv("FW_LANE"):
        sys.path.insert(0, str(Path(shutil.which("fw")).resolve().parent))
        from fwlib import build, slots
        build.heavy(slots.current(), [sys.executable, "-B", str(here / "compare.py"), out, "--swift"], "flight-reference", cwd=here)
    else:
        compile_swift()
    subprocess.run(["cargo", "build", "-j", "5", "--release", "--example", "flight",
                    "--target-dir", out / "target"], cwd=crate, check=True)

def cases():
    rng = random.Random(4044)
    for i in range(64 + args.cases):
        def rect():
            return [rng.uniform(-500, 500), rng.uniform(-500, 500), rng.uniform(1, 700), rng.uniform(1, 700)]
        a, b = rect(), rect()
        if i < 64:
            a, b = [10, 20, 40, 30], [100, 50, 300, 400]
        row = [0, i, *a, *b, rng.random(), rng.uniform(0, 40), rng.uniform(0, 30), *rect(), *rect()]
        yield row
        yield [2, *row[1:]]
        yield [3, *row[1:]]
        if i < 2048:
            yield [6, *row[1:]]
    limits = [0., -0., 1., -1., 100000., 100001., sys.float_info.max, -sys.float_info.max, math.inf, -math.inf, math.nan]
    for i in range(2048):
        digits = [limits[(i + j * 3) % len(limits)] if i < 1024 else rng.uniform(-200000, 200000) for j in range(3)]
        yield [7, i, *digits] + [0]*16
    for i in [0, 1, 7, 8, 9, 255]:
        for n in [0, 1, 8, 27, 28, 40, 2048]:
            yield [4, i, n] + [0]*18
    for i in range(256):
        raw = [-2**63, 2**63-1, i-2][min(i,2)]
        value = struct.unpack(">d", struct.pack(">q",raw))[0]
        yield [5, i, value, rng.random(), rng.random(), rng.uniform(-7,7)] + [0]*15
    signed_nans = [struct.unpack(">d", n.to_bytes(8, "big"))[0] for n in
                   (0xfff8000000000000, 0x7ff8000000001234, 0xfff8000000001234)]
    for i, v in enumerate([0, -0., -1, 1, 2**63-1, -2**63, 5e-324, sys.float_info.max, -sys.float_info.max,
                           math.nan, math.inf, -math.inf, *signed_nans]):
        for j in range(8):
            values = [10, 50, 20.5, 0.82, 0.2, -30, 0.1, 2]
            values[j] = v
            yield [1, i, *values, *([0] * 11)]

def bits(x):
    return struct.pack(">d", x).hex()

def compare():
    rows = cases()
    count = patterns = 0
    while True:
        inputs = [" ".join(map(bits, row)) for row in itertools.islice(rows, 1024)]
        if not inputs:
            break
        data = ("\n".join(inputs) + "\n").encode()
        def run(program):
            return subprocess.run([program], input=data, stdout=subprocess.PIPE, check=True).stdout.splitlines()
        a, b = run(swift), run(rust)
        if len(a) != len(inputs) or len(b) != len(inputs):
            sys.exit(f"expected {len(inputs)} lines, Swift {len(a)}, Rust {len(b)}")
        for i, (left, right) in enumerate(zip(a, b)):
            if left != right:
                x, y = left.split(), right.split()
                j = next((k for k, (s, r) in enumerate(zip(x, y)) if s != r), min(len(x), len(y)))
                sys.exit(f"case {count+i}, field {j}, Swift {x[j:j+1]}, Rust {y[j:j+1]}\n{inputs[i]}")
            patterns += len(left.split())
        count += len(a)
    print(f"{count} equal cases, {patterns} bit patterns")

def measure(program, name):
    times, peaks, checks = [], [], []
    for _ in range(5):
        output, _, seconds, peak = measure_bytes(program, name, high_resolution=True)
        if not output.strip() or (checks and output != checks[0]):
            sys.exit(f"{name}: missing or inconsistent checksum from {program}")
        times.append(round(float(seconds) * 1000, 3))
        peaks.append(peak)
        checks.append(output)
    print(name, program.name, "ms", times, "peak RSS bytes", peaks, flush=True)
    return checks, statistics.median(times), statistics.median(peaks)

compare()
if args.bench:
    for name in ["frames", "sample", "geometry", "turn"]:
        a, t, m = measure(swift, name)
        b, u, n = measure(rust, name)
        if a != b:
            sys.exit(f"checksum Swift {a}, Rust {b}")
        print("time and RSS factors", t/u, m/n)
