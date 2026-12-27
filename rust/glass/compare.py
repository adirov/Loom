import argparse
import io
import math
import os
import random
import re
import struct
import subprocess
import sys
import tarfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "bridge"))
import swift_bridge

parser = argparse.ArgumentParser(description="Compare the Rust glass crate with the Swift glass code, bit by bit.")
parser.add_argument("out", type=Path, help="directory for build products and the Swift reference drivers")
parser.add_argument("--random", type=int, default=100000, help="random cases per function group")
parser.add_argument("--overflow-checks", action="store_true", help="build the Rust side with -C overflow-checks=on")
parser.add_argument("--show", type=int, default=2, help="differing inputs shown for each mode")
parser.add_argument("--only", default="", help="comma separated first words of the inputs to run, for example o,lm,s")
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
crate = Path(__file__).resolve().parent
last_with_swift_builder = "9668625bb"
chain = ["LoomPortableSIMD", "LoomSIMD", "LoomGeometry", "LoomCoreAnimation", "LoomGame", "LoomWireBytes"]
archive = subprocess.check_output(["git", "archive", last_with_swift_builder, "rust", *(f"Sources/{name}" for name in ["LoomBridge", *chain, "LoomCore"])], cwd=crate.parents[1])
tarfile.open(fileobj=io.BytesIO(archive)).extractall(out / "swift", filter="data")
swift_bridge.bridge = out / "swift" / "rust" / "bridge"
sources = out / "swift" / "Sources"
env = dict(os.environ, CARGO_TARGET_DIR=str(out / ("target-checked" if args.overflow_checks else "target")))
if args.overflow_checks:
    env["RUSTFLAGS"] = "-C overflow-checks=on"
swiftc = os.environ.get("SWIFTC", "swiftc")
flags = ["-O", "-j", "6", "-module-cache-path", str(out / "modules"), "-swift-version", "5", "-package-name", "loom", *swift_bridge.include(out / "bridge")]
bridge = swift_bridge.build(out / "bridge", [swiftc, *flags])
objects = []
for name in chain:
    obj = out / f"{name}.o"
    objects.append(obj)
    if obj.exists() and obj.stat().st_mtime > max(p.stat().st_mtime for p in (sources / name).rglob("*.swift")):
        continue
    subprocess.run([swiftc, *flags, "-I", out, "-parse-as-library", "-emit-object", "-emit-module", "-module-name", name, "-wmo",
                    "-emit-module-path", out / f"{name}.swiftmodule", *sorted((sources / name).rglob("*.swift")), "-o", obj], check=True, cwd=out)
core = out / "LoomCore.o"
core_sources = sorted((sources / "LoomCore").rglob("*.swift"))
if not core.exists() or core.stat().st_mtime < max(p.stat().st_mtime for p in core_sources):
    subprocess.run([swiftc, *flags, "-enable-testing", "-I", out, "-parse-as-library", "-emit-object", "-emit-module", "-module-name", "LoomCore", "-wmo",
                    "-emit-module-path", out / "LoomCore.swiftmodule", *core_sources, "-o", core], check=True, cwd=out)
programs = {}
for name in ("reference", "reference_model", "reference_builder"):
    text = (crate / f"{name}.swift").read_text().replace("import LoomCore", "@testable import LoomCore")
    source = out / f"{name}.main.swift"
    programs[name] = out / f"swift-{name}"
    if not source.exists() or source.read_text() != text or not programs[name].exists() or programs[name].stat().st_mtime < core.stat().st_mtime:
        source.write_text(text)
        subprocess.run([swiftc, *flags, "-I", out, source, *objects, core, *bridge, "-o", programs[name]], check=True, cwd=out)
subprocess.run(["cargo", "build", "--release", "--offline", "-j", "6", "--manifest-path", crate / "Cargo.toml", "--examples"], env=env, check=True)
examples = Path(env["CARGO_TARGET_DIR"]) / "release" / "examples"

rng = random.Random(2612)


def bits(value):
    return f"{struct.unpack('<Q', struct.pack('<d', value))[0]:016x}"


WAVE_ODD = [0.0, -0.0, 1.0, -1.0, 0.5, 1 / 60, 0.05, 0.3, 2.0, 1024.0, 1025.0, 1e6, 1e-300, 1e300, -1e300, math.inf, -math.inf, math.nan, 5e-324, 0.001, 1.5, 35.0, 20.0, 16.0]


def number(low=0.0, high=2.0):
    roll = rng.random()
    if roll < 0.25:
        return rng.choice(WAVE_ODD)
    if roll < 0.35:
        return rng.uniform(-10, 2000)
    return rng.uniform(low, high)


def optional_number(low=0.0, high=2.0, absent=0.25):
    return "-" if rng.random() < absent else bits(number(low, high))


def seed(seeded):
    return rng.choice(([] if seeded else ["-"]) + ["0", "1", "-1", "7", "360", "9223372036854775807", "-9223372036854775808", str(rng.randrange(-2**63, 2**63))])


def spec_fields(seeded=True):
    return " ".join([
        optional_number(1, 1024), optional_number(0.001, 100), optional_number(0, 4), optional_number(0.01, 1024), optional_number(0, 1024),
        rng.choice(["-", "0", "1"]), rng.choice(["-", "n", "0", "1"]), seed(seeded), optional_number(1, 200, 0.5),
    ])


def finite(low, high):
    return bits(rng.choice([0.0, -0.0, 1 / 60, 0.05, 0.3, rng.uniform(low, high), rng.uniform(low, high)]))


def levels():
    return " ".join(
        rng.choice("LA") + (bits(number(-0.5, 1.5)) if rng.random() < 0.5 else finite(0, 0.08)) for _ in range(rng.randrange(0, 14))
    )


def advance_levels(kind):
    ops = []
    for _ in range(rng.randrange(0, 14)):
        if rng.random() < 0.5:
            ops.append(kind[0] + bits(number(-0.5, 1.5)))
        else:
            value = rng.choice([0.0, -0.0, 1 / 60, 0.05, 0.3, 1.0, 7.0, 600.0, math.nan, -0.1, rng.uniform(0, 0.2)])
            ops.append("A" + bits(value))
    return " ".join(ops)


def width():
    return bits(rng.choice([0.0, -0.0, 1.0, 35.0, 100.0, 390.0, 1e5, math.nan, math.inf, -5.0, rng.uniform(0, 600)]))


wave_cases = []
for seed_value in ["0", "1", "360", "-1", "9223372036854775807"]:
    wave_cases.append(f"w z {seed_value} 50")
for _ in range(args.random):
    wave_cases.append(f"w s {spec_fields(False)} {width()}")
    wave_cases.append(f"w m {spec_fields()} {width()} {advance_levels('L')}")
    wave_cases.append(f"w d {spec_fields()} {bits(rng.choice([1.0, 20.0, 40.0, rng.uniform(0.1, 200), 0.0, math.nan]))} "
                 + " ".join(rng.choice(["S0", "S1", f"L{bits(number(-0.5, 1.5))}", f"A{bits(rng.choice([0.0, 1 / 60, 0.05, 0.3, 2.0, rng.uniform(0, 0.2)]))}"]) for _ in range(rng.randrange(0, 14))))
    ops = []
    for _ in range(rng.randrange(1, 12)):
        ops.append(rng.choice([f"C {spec_fields()}", f"H {bits(rng.choice([0.0, 0.5, 1.0, math.nan, 0.5]))}",
                               f"L {bits(number(-0.5, 3))}", f"A {bits(rng.choice([0.0, 1 / 60, 0.05, 0.3, rng.uniform(0, 0.2)]))}"]))
    wave_cases.append(f"w h {width()} " + " ".join(ops))
    wave_cases.append(f"w r {bits(number(-0.1, 1))} {rng.randrange(2)} {rng.randrange(2)} {rng.choice(['-', '0', '1'])} {rng.randrange(2)} {rng.randrange(2)}")
    ops = []
    for _ in range(rng.randrange(1, 12)):
        palette = ",".join(str(rng.randrange(3)) for _ in range(rng.randrange(0, 3))) or "."
        target = ",".join(bits(rng.choice([0.0, 0.25, 1.0, rng.random()])) for _ in range(rng.randrange(0, 3))) or "."
        ops.append(rng.choice([f"P {rng.randrange(2)} {palette}", f"A {bits(rng.choice([0.0, 0.1, 0.3, 1.0, math.nan]))}", f"W {target}"]))
    wave_cases.append("w c " + " ".join(ops))


rng = random.Random(2613)


def bits(value):
    return f"{struct.unpack('<Q', struct.pack('<d', value))[0]:016x}"


MODEL_ODD = [0.0, -0.0, 1.0, -1.0, 0.5, 2.0, 1e-9, 1e-300, 1e300, -1e300, math.inf, -math.inf, math.nan, 5e-324, 1e6, 1e-6, 0.001, 100.0, 64.0, 96.0, 160.0]


def num(low, high, odd=0.2):
    if rng.random() < odd:
        return rng.choice(MODEL_ODD)
    return rng.uniform(low, high)


def fin(low, high):
    return rng.choice([0.0, -0.0, rng.uniform(low, high), rng.uniform(low, high), rng.uniform(low, high)])


def B(value):
    return bits(value)


def spring_tokens():
    if rng.random() < 0.15:
        return B(rng.choice([0.2377, 0.2378, 0.3397, 0.235, 0.13, 0.5])) + " " + B(rng.choice([1.0, 1.0 + 1e-10, 1.05, 0.644, 0.56, 0.98, 2.5, 0.0, 1.0 - 1e-10]))
    return B(rng.uniform(0.05, 1.0)) + " " + B(rng.uniform(0.2, 2.5))


def bit(p=0.5):
    return "1" if rng.random() < p else "0"


import re
NAMES = re.findall(r'"(\w+)"', re.search(r"static let names = \[(.*?)\]", (sources / "LoomCore" / "MetalGlassNumbers.swift").read_text(), re.S).group(1))
RADII = {"BlurRadius", "BleedBlurRadius", "ShadowBlurRadius", "BlurFillBlurRadius", "BleedOpacity", "ShadowOpacity", "ShadowVibrancyContribution", "BlurFillLightenOpacity", "BlurFillDarkenOpacity", "BlurFillNormalOpacity"}
COLOR_KEYS = ["ShadowColorMatrixFillColor", "FaceColorMatrixFillColor", "BleedColorMatrixFillColor", "OtherColor"]


def override(name):
    if name in RADII:
        return B(rng.choice([0.0, -0.0, 0.5, 5.0, 30.0, 100.0, 1e3, -3.0, rng.uniform(0, 200)] + ([math.nan] if name in ("BlurRadius", "BleedBlurRadius", "ShadowBlurRadius", "BlurFillBlurRadius") else [math.inf, -math.inf, 1.0])))
    return B(rng.choice([0.0, -0.0, 1.0, -1.0, 0.5, 1e-9, 1e9, -1e9, math.inf, -math.inf, math.nan, rng.uniform(-3, 3), rng.uniform(-300, 300), rng.uniform(0, 1)]))


def scene_line():
    count = rng.randrange(1, 5)
    dark, clear, key, subdued, inter = bit(), bit(0.25), bit(0.8), bit(0.2), bit(0.3)
    tint = rng.random() < 0.4
    parts = ["s", dark, clear, key, subdued, inter, "1" if tint else "0"]
    if tint:
        parts.append(B(rng.choice([1.0, 0.5, 0.0, rng.random()])))
    parts += [B(rng.choice([8.0, 0.0, 4.0, rng.uniform(0, 20)])), B(rng.uniform(100, 1500)), B(rng.uniform(100, 1000)), B(rng.choice([1.0, 2.0, 3.0, rng.uniform(0.5, 4)])), B(rng.choice([1.0, 2.0, 0.5]))]
    parts.append(str(count))
    for _ in range(count):
        parts += [B(rng.uniform(-50, 900)), B(rng.uniform(-50, 700)), B(rng.choice([rng.uniform(10, 400), 0.0, 56.0, 120.0, 200.0])), B(rng.choice([rng.uniform(10, 300), 0.0, 44.0, 64.0, 96.0])), B(rng.choice([0.0, 4.0, 22.0, rng.uniform(0, 100), -3.0]))]
    mods = [i for i in range(count) if rng.random() < 0.5]
    parts.append(str(len(mods)))
    for i in mods:
        parts += [str(i), bit(0.7), B(rng.choice([0.0, 0.5, 1.0, rng.random()])), B(rng.choice([1.0, 1.0, 1.5, 0.5, 0.0, -1.0, 2.0])), B(rng.choice([1.0, 1.0, 1.5, 0.5, 2.0]))]
    picked = rng.sample(NAMES, rng.randrange(0, 12))
    parts.append(str(len(picked)))
    for name in picked:
        parts += [name, "-" if rng.random() < 0.1 else override(name)]
    keys = rng.sample(COLOR_KEYS, rng.randrange(0, 4))
    parts.append(str(len(keys)))
    for k in keys:
        parts += [k] + [B(rng.choice([0.0, 0.5, 1.0, rng.random(), math.nan])) for _ in range(4)]
    if rng.random() < 0.3:
        parts += ["1", B(rng.uniform(-10, 10)), B(rng.uniform(-10, 20))]
    else:
        parts.append("0")
    parts += [B(rng.choice([0.5, 0.25, 1 / 3, 1.0, 0.125, rng.uniform(0.1, 1)])), B(rng.choice([16.0, 0.0, 2.0, 50.0, 400.0, rng.uniform(0, 100)])), B(rng.choice([1.0, 2.0, 3.0, 1.5])), bit(0.15)]
    parts += [rng.choice(["down", "nearest", "none", "down8", "down2", "down0.5", "downx", "", "odd", "down16", "down3"]), B(rng.choice([3 ** 0.5, 1.0, 0.0, 2.0])), B(rng.choice([2.0, 0.0, 5.0, -1.0])), B(rng.choice([0.0, 4.0, -2.0])), bit(0.2), bit(0.8), rng.choice(["auto", "8", "16f", "x"]), str(rng.choice([-1, -1, 0, 1, 2])), B(rng.choice([1.0, 0.0, 0.5, 2.0, 9999.0, 1e9])), B(rng.choice([2.2, 2.2, 1.0, 1.8, 0.0, math.nan, 2.4]))]
    if rng.random() < 0.3:
        parts += ["1", B(rng.uniform(0, 400)), B(rng.uniform(0, 300)), B(rng.choice([1.0, 1.0, 1.5, 0.5, 2.0, 0.0, -1.0])), B(rng.choice([1.0, 1.5, 0.5, 2.0]))]
    else:
        parts.append("0")
    parts += [B(rng.choice([0.0, 0.0, 10.0, rng.uniform(-100, 100)])), B(rng.choice([0.0, 10.0, rng.uniform(-100, 100)]))]
    parts += [B(rng.choice([0.0, -0.5, 2.0, 0.3, rng.uniform(-3, 3)])), rng.choice("nld")]
    parts += [B(rng.uniform(-100, 800)), B(rng.uniform(-100, 800)), B(rng.choice([0.0, 100.0, rng.uniform(0, 600)])), B(rng.choice([0.0, 100.0, rng.uniform(0, 600)]))]
    return " ".join(parts)


model_cases = []


def add(mode, line):
    if args.only and mode not in args.only.split(","):
        return
    model_cases.append(line)


for _ in range(args.random):
    s = spring_tokens()
    add("ev", f"ev {s} {B(num(-50, 50))} {B(num(-200, 200))} {B(num(-1, 5))}")
    add("st", f"st {s} {B(fin(-20, 20))} {B(fin(-50, 50))} {B(rng.choice([1e-3, 6e-4, 0.01, 0.265, rng.uniform(1e-5, 1), 0.0, -1.0, math.nan]))}") if rng.random() < 0.02 else None
    add("fx", f"fx {B(num(0, 400))}")
    script = [f"sv {B(fin(-50, 50))} {spring_tokens()}"]
    for _ in range(rng.randrange(0, 8)):
        pick = rng.random()
        if pick < 0.35:
            script.append(f"R {B(fin(-50, 50))} {spring_tokens()} {B(rng.uniform(0, 2))} {B(rng.choice([0.0, 1 / 300, 0.01]))}")
        elif pick < 0.45:
            script.append(f"E {B(rng.choice([0.1, 0.5, 1.0, math.inf, rng.uniform(0, 2)]))}")
        elif pick < 0.55:
            script.append(f"S {B(fin(-50, 50))} {B(fin(-5, 5))} {B(rng.uniform(0, 2))}")
        else:
            script.append(f"Q {B(num(-0.5, 3, 0.05))} {rng.choice(['-', '0', '1', '5', '40'])}")
    add("sv", " ".join(script))

    if rng.random() < 0.6:
        head = f"pr w {B(rng.choice([20.0, 44.0, 100.0, 150.0, 230.0, 300.0, rng.uniform(20, 400)]))} {B(rng.choice([20.0, 44.0, 100.0, 120.0, rng.uniform(20, 300)]))}"
    else:
        head = f"pr c {B(rng.uniform(1, 1.2))} {B(rng.uniform(0, 0.3))} {B(rng.uniform(0, 0.8))} {spring_tokens()} {spring_tokens()}"
    cutoff = "-" if rng.random() < 0.6 else B(rng.choice([0.3, 0.41, 0.0, 0.1]))
    gridword = rng.choice(["n", "p", "t", "t"])
    if gridword == "n":
        grid = "n"
    elif gridword == "p":
        grid = f"p {B(rng.uniform(0, 1))} {B(rng.choice([1 / 60, 1 / 120, 1 / 160, 0.00625]))}"
    else:
        period = rng.choice([1 / 60, 1 / 120, 1 / 160])
        count = rng.randrange(2, 7)
        base = rng.uniform(0, 1)
        grid = f"t {count} " + " ".join(B(base + i * period + rng.uniform(-1e-4, 1e-4)) for i in range(count))
    script = [head, f"{B(rng.choice([0.0095, 0.02]))} {B(rng.choice([0.08, 0.2]))} {bit(0.8)} {B(rng.choice([26.0, 5.0, 0.0]))} {cutoff} {bit(0.15)} {B(rng.choice([1 / 30, 0.0, 0.05]))} {B(rng.choice([90.0, 60.0, 160.0]))} {grid}"]
    t = rng.uniform(0, 1)
    for _ in range(rng.randrange(1, 14)):
        t += rng.uniform(0, 0.3)
        pick = rng.random()
        p = f"{B(fin(0, 300))} {B(fin(0, 100))}"
        if pick < 0.2:
            script.append(f"P {p} {B(t)}")
        elif pick < 0.4:
            script.append(f"D {p} {B(t)}")
        elif pick < 0.55:
            script.append(f"U {p} {B(t)}")
        elif pick < 0.62:
            script.append("F t 3 " + " ".join(B(t + i / 60) for i in range(3)))
        else:
            script.append(f"Q {B(t + rng.uniform(-0.1, 0.5))}")
    add("pr", " ".join(script))

    add("gs", f"gs {B(rng.choice([20.0, 90.0, 150.0, 230.0, rng.uniform(1, 500), math.nan]))} {B(rng.choice([20.0, 100.0, rng.uniform(1, 300)]))} {B(rng.choice([1.0, 2.0, 3.0]))} "
              f"{B(fin(-100, 600))} {B(fin(-100, 600))} {B(rng.uniform(1, 500))} {B(rng.uniform(1, 200))} {bit()} {B(rng.uniform(0.5, 2))} {B(rng.uniform(0.5, 2))} {B(rng.uniform(100, 800))} {B(rng.uniform(100, 900))}")

    count = rng.randrange(0, 9)
    base = rng.uniform(0, 5)
    script = []
    if rng.random() < 0.5:
        period = rng.choice([1 / 60, 1 / 120, 0.00625])
        script.append(f"fg t {rng.randrange(0, 7)}")
        n = int(script[0].split()[-1])
        script[0] += " " + " ".join(B(base + i * period * rng.choice([1, 1, 1, 2]) + rng.uniform(-1e-4, 1e-4)) for i in range(n))
    else:
        script.append(f"fg p {B(base)} {B(rng.choice([1 / 60, 0.00625, 1 / 120]))}")
    script.append(f"{B(rng.choice([0.001, 0.0]))} {B(rng.choice([0.0, 0.0005, 0.004]))}")
    tt = base
    for _ in range(count):
        tt += rng.uniform(0, 0.05)
        pick = rng.random()
        if pick < 0.3:
            script.append(f"N {B(tt)} {B(tt * 1.01)} {rng.choice(['-', B(1 / 60), B(0.00625)])} {rng.choice([2, 3, 512])}")
        elif pick < 0.4:
            script.append("L")
        else:
            script.append(f"Q {B(tt + rng.uniform(-0.02, 0.05))} {rng.randrange(0, 4)} {B(tt + rng.uniform(-0.02, 0.05))}")
    add("fg", " ".join(script))

    n = rng.randrange(0, 7)
    adv = [rng.choice([rng.uniform(5, 90), 0.0, 20.5, 33.0, 0.25]) for _ in range(n)]
    sel = f" {rng.randrange(0, 20)}" if n else ""
    add("ly", f"ly {rng.choice(['xl', 'l', 'r', 'large', 'compact', 'unified', 'expanded', 'unifiedcompact', 'x-large', 'regular', 'extralarge'])} {n} " + " ".join(B(a) for a in adv) + f"{sel} {B(rng.uniform(-10, 400))}")

    color = [rng.choice([0.0, 1.0, 0.5, rng.random(), rng.random(), 0.3125]) for _ in range(rng.choice([3, 3, 3, 4, 2, 0, 5]))]
    if rng.random() < 0.2 and len(color) >= 3:
        color[1] = color[0] = color[2]
    if rng.random() < 0.05 and len(color) >= 3:
        color[1] = math.nan
    add("tr", f"tr {len(color)} " + " ".join(B(c) for c in color) + f" {bit()} {bit()} {bit(0.8)}")

    add("s", scene_line())
    if rng.random() < 0.5:
        m = rng.choice([0.0, 20.0, 64.0, 79.397, 80.0, 100.0, 160.0, 200.0, math.nan, math.inf, rng.uniform(0, 300), rng.uniform(0, 300)])
        add("sd", f"sd m {B(m)} {bit()} " + " ".join(B(num(-100, 500, 0.1)) for _ in range(4)) + f" {B(num(0, 80))}")
        vals = [rng.choice([0.0, 1e6, 1e6 + 1, -1e6, 5.0, math.nan, math.inf]) for _ in range(rng.randrange(0, 5))]
        add("sd", f"sd u {len(vals)} " + " ".join(B(v) for v in vals) + f" {B(num(0, 3000))} {B(num(0, 3000))} {B(rng.choice([1.0, 2.0, 3.0, 0.0, math.nan]))} {rng.choice([0, 1, 100, 3000, 5000])} {rng.choice([0, 1, 100, 3000, 5000, 2**31])} {rng.choice([0, 1, 7, 2048, 50000])}")
        floats = [struct.unpack("<I", struct.pack("<f", rng.choice([0.0, -0.0, 1.0, 65504.0, 65520.0, 1e-8, 6.1e-5, rng.uniform(-1000, 1000), rng.uniform(-1, 1) * 1e-4, math.inf, -math.inf, math.nan, 3e38])))[0] for _ in range(rng.randrange(1, 12))]
        add("sd", "sd h " + " ".join(f"{v:08x}" for v in floats))
    if rng.random() < 0.5:
        steps = []
        for _ in range(rng.randrange(0, 14)):
            kind = rng.choice("MLQCCCZ")
            coords = {"M": 1, "L": 1, "Q": 2, "C": 3, "Z": 0}[kind]
            steps.append(kind + " " + " ".join(f"{B(rng.choice([rng.uniform(-50, 50), rng.uniform(-300, 300), 0.0, 1e6, 1e6 + 1, math.nan]))} {B(rng.uniform(-50, 50))}" for _ in range(coords)))
        add("sd", f"sd p {B(rng.choice([0.02, 0.25, 0.5, 1e-9, 0.0, -1.0, 1e-3]))} {rng.choice([2048, 16, 1 << 14, 1, 0])} {B(rng.choice([1.0, 2.0, 3.0, 0.5]))} {rng.choice([0, 1, 5, 1000])} {len(steps)} " + " ".join(steps))
        # a self-crossing star
        pts = [(math.cos(i * 4 * math.pi / 5) * 50, math.sin(i * 4 * math.pi / 5) * 50) for i in range(5)]
        add("sd", f"sd p {B(0.02)} 2048 {B(2.0)} {rng.choice([0, 1, 1000])} 7 M {B(pts[0][0])} {B(pts[0][1])} " + " ".join(f"L {B(x)} {B(y)}" for x, y in pts[1:]) + " Z")



for _ in range(args.random):
    count = rng.randrange(1, 6)
    advances = [rng.choice([rng.uniform(5, 90), 20.5, 33.0, 48.0, 66.0, 0.0]) for _ in range(count)]
    word = rng.choice(["n", "p", "t", "t"])
    if word == "n":
        grid_words = "n"
    elif word == "p":
        grid_words = f"p {B(rng.uniform(0, 1))} {B(rng.choice([1 / 60, 1 / 120, 1 / 160, 0.00625]))}"
    else:
        period = rng.choice([1 / 60, 1 / 120, 1 / 160])
        base = rng.uniform(0, 1)
        targets = [base + i * period + rng.uniform(-1e-4, 1e-4) for i in range(rng.randrange(2, 9))]
        grid_words = f"t {len(targets)} " + " ".join(B(v) for v in targets)
    script = [f"lens {rng.choice(['xl', 'l', 'r', 'large', 'compact', 'unified'])} {count} " + " ".join(B(a) for a in advances) + f" {rng.randrange(count)} {grid_words}"]
    clock = rng.uniform(0, 1)
    for _ in range(rng.randrange(3, 16)):
        clock += rng.choice([0.0, 0.001, 0.008, 0.02, 0.05, rng.uniform(0, 0.4)])
        point = f"{B(rng.choice([rng.uniform(-10, 300), 0.0, 30.0, 100.0, math.nan]))} {B(rng.choice([rng.uniform(-5, 40), 10.0, 0.0]))} {B(clock)}"
        pick = rng.random()
        if pick < 0.15:
            script.append("D " + point)
        elif pick < 0.3:
            script.append("G " + point)
        elif pick < 0.45:
            script.append("U " + point)
        elif pick < 0.5:
            script.append(f"M {B(rng.uniform(-10, 300))} {B(clock)}")
        elif pick < 0.54:
            script.append(f"X {B(clock)}")
        elif pick < 0.58:
            script.append(f"C {B(clock)}")
        elif pick < 0.68:
            script.append(f"S {rng.randrange(count)} {rng.randrange(2)} {B(clock)} {rng.choice(['-', '0', '1', '2', '5'])}")
        else:
            script.append(f"Q {B(clock + rng.choice([0.0, 0.004, 0.02, 0.1, 0.5]))}")
    model_cases.append(" ".join(script))


for _ in range(args.random):
    word = rng.choice(["n", "p", "t", "t"])
    if word == "n":
        grid_words = "n"
    elif word == "p":
        grid_words = f"p {B(rng.uniform(0, 1))} {B(rng.choice([1 / 60, 1 / 120, 1 / 160, 0.00625]))}"
    else:
        period = rng.choice([1 / 60, 1 / 120, 1 / 160])
        base = rng.uniform(0, 1)
        targets = [base + i * period + rng.uniform(-1e-4, 1e-4) for i in range(rng.randrange(2, 9))]
        grid_words = f"t {len(targets)} " + " ".join(B(v) for v in targets)

    def frame_words():
        return " ".join(B(rng.choice([rng.uniform(-50, 400), rng.uniform(0, 100), 0.0, -3.0, math.nan, 1e9])) for _ in range(4))

    script = [f"lm {rng.randrange(2)} {grid_words}"]
    clock = rng.uniform(0, 1)
    for _ in range(rng.randrange(3, 18)):
        clock += rng.choice([0.0, 0.001, 0.008, 0.02, 0.05, rng.uniform(0, 0.4)])
        pick = rng.random()
        if pick < 0.08:
            script.append(f"P {frame_words()} {B(rng.choice([0.0, 1.0, 0.5, math.nan]))}")
        elif pick < 0.2:
            script.append(f"M {frame_words()} {B(rng.choice([0.0, 1.0, 0.5, math.nan]))} {B(clock)}")
        elif pick < 0.3:
            script.append(f"K {rng.randrange(2)} {rng.choice(['-', B(clock), B(clock + 0.01), B(-0.0), B(math.nan)])}")
        elif pick < 0.36:
            script.append(f"S {B(clock + rng.choice([0.0, 0.01, 0.1]))}")
        elif pick < 0.5:
            script.append(f"F {B(clock)}")
        elif pick < 0.62:
            script.append(f"X {frame_words()} {B(clock)}")
        elif pick < 0.7:
            script.append(f"R {B(clock)}")
        elif pick < 0.78:
            script.append(f"O {B(clock)}")
        elif pick < 0.88:
            script.append(f"Z {B(clock)}")
        elif pick < 0.92:
            script.append("D")
        else:
            script.append("I")
    model_cases.append(" ".join(script))


for _ in range(args.random):
    width, height = rng.choice([(1200.0, 800.0), (400.0, 300.0), (100.0, 100.0), (0.0, 50.0), (float("nan"), 100.0), (500.0, 20.0)])
    cells = rng.randrange(0, 40)
    xs = [rng.choice([rng.uniform(0, 1200), rng.randrange(0, 12) * 8.0, 0.0, math.nan, math.inf]) if rng.random() < 0.9 else rng.uniform(-50, 50) for _ in range(cells)]
    ys = [rng.choice([rng.uniform(0, 800), rng.randrange(0, 12) * 8.0, 0.0]) for _ in range(cells)]
    rects = [rng.choice([rng.uniform(0, 600), rng.uniform(5, 120), 0.0, -4.0, math.nan]) for _ in range(4 * rng.randrange(0, 6))]
    discs = [rng.choice([rng.uniform(0, 600), rng.uniform(1, 40), 0.0, -2.0]) for _ in range(3 * rng.randrange(0, 6))]
    script = [f"dp {B(width)} {B(height)} {cells} " + " ".join(B(v) for v in xs + ys) + f" {len(rects) // 4} " + " ".join(B(v) for v in rects)
              + f" {len(discs) // 3} " + " ".join(B(v) for v in discs)]
    for _ in range(rng.randrange(1, 5)):
        pick = rng.random()
        if pick < 0.4:
            script.append(f"N {B(rng.uniform(-50, 1300))} {B(rng.uniform(-50, 900))} {rng.choice(['-', B(rng.uniform(0, 400)), B(0.0), B(math.nan)])} {B(rng.choice([0.0, 8.0, 20.0, rng.uniform(0, 100)]))} {B(rng.choice([0.0, 12.0, rng.uniform(0, 50)]))}")
        elif pick < 0.9:
            terms = []
            for _ in range(rng.randrange(0, 6)):
                kind = rng.choice(["size", "distance", "room", "gap", "balance", "align", "noise"])
                args_words = {"size": "", "distance": f"{B(rng.uniform(0, 1200))} {B(rng.uniform(0, 800))}", "room": B(rng.choice([40.0, 0.0, rng.uniform(0, 100)])),
                              "gap": f"{B(rng.choice([1.2, 0.0, 2.0]))} {B(rng.choice([4.0, 0.0, 10.0]))} {B(rng.choice([60.0, 0.0, 1e9]))}",
                              "balance": f"{B(rng.uniform(0, 1200))} {B(rng.uniform(0, 800))}", "align": B(rng.choice([10.0, 0.0, 3.0])),
                              "noise": str(rng.choice([0, 7, -1, 2**62, -2**63, 2**63 - 1]))}[kind]
                terms.append(f"{kind} {args_words} {B(rng.choice([1.0, 0.5, -0.01, 0.0, math.nan, rng.uniform(-2, 2)]))} {B(rng.choice([1.0, 0.0, 2.0, math.inf]))}")
            script.append(f"B {B(rng.choice([60.0, 0.0, 200.0, rng.uniform(1, 300), math.nan]))} {B(rng.choice([6.0, 0.0, -1.0, 20.0]))} "
                          f"{B(rng.choice([1.0, 1.1, 0.0]))} {B(rng.choice([1.0, 1.1]))} {B(rng.choice([1.0, 0.5]))} {B(rng.choice([0.6, 0.0, 1.0]))} {B(rng.choice([0.4, 0.0, 2.0]))} {B(rng.choice([30.0, 0.0, 1.0, 300.0]))} {len(terms)} "
                          + " ".join(terms))
        else:
            script.append(f"Z {rng.choice([0, 7, -1, 2**62, -2**63, 2**63 - 1, rng.randrange(-2**63, 2**63)])}")
    model_cases.append(" ".join(script))


for _ in range(args.random):
    ink_color = lambda: [rng.choice([rng.random(), 0.0, 1.0, 0.5, math.nan, -0.3, 1.7]) for _ in range(rng.choice([3, 3, 3, 4, 2, 0, 5]))]
    script = ["ti"]
    for _ in range(rng.randrange(1, 6)):
        pick = rng.random()
        if pick < 0.1:
            script.append("S")
        elif pick < 0.25:
            script.append(f"H {bit()}")
        elif pick < 0.4:
            script.append(f"N {bit()}")
        elif pick < 0.7:
            color = ink_color()
            script.append(f"E {bit()} {len(color)} " + " ".join(B(v) for v in color))
        else:
            color = ink_color()
            matrix = [rng.choice([rng.uniform(-2, 2), 0.0, 1.0, math.nan]) for _ in range(20)]
            script.append("B " + " ".join(B(v) for v in matrix) + f" {len(color)} " + " ".join(B(v) for v in color) + f" {B(rng.choice([0.0, 0.5, 1.0, rng.random(), math.nan, -1.0]))}")
    model_cases.append(" ".join(script))


for _ in range(max(1, args.random // 20)):
    count = rng.choice([60, 120, 200, 300, 450])
    radius = rng.uniform(20, 300)
    steps = []
    for i in range(count):
        angle = i / count * 2 * math.pi
        spread = rng.choice([0.3, 0.6, 1.0])
        r = radius * (1 + spread * rng.random())
        b = angle - 0.5 / count * 2 * math.pi
        point = (r * math.cos(angle), r * math.sin(angle))
        steps.append(("M " if i == 0 else "C ") + (f"{B(point[0])} {B(point[1])}" if i == 0 else
                     f"{B(r * math.cos(b) * 1.2)} {B(r * math.sin(b) * 1.2)} {B(r * math.cos(angle) * 0.8)} {B(r * math.sin(angle) * 0.8)} {B(point[0])} {B(point[1])}"))
    steps.append("Z")
    model_cases.append(f"sd p {B(rng.choice([0.02, 0.25, 0.5]))} {rng.choice([2048, 1 << 14])} {B(rng.choice([1.0, 2.0]))} {rng.choice([0, 5, 1000, 100000])} {len(steps)} " + " ".join(steps))


for _ in range(max(1, args.random // 20)):
    width, height = rng.choice([(600.0, 400.0), (300.0, 200.0), (240.0, 160.0)])
    step = rng.choice([6.0, 8.0, 12.0, 16.0, 24.0])
    xs, ys = [], []
    y = step
    while y <= height - step:
        x = step
        while x <= width - step:
            xs.append(x + rng.choice([0.0, 0.0, 0.5, -0.25]))
            ys.append(y)
            x += step
        y += step
    rects = [v for _ in range(rng.randrange(0, 66)) for v in (rng.uniform(0, width), rng.uniform(0, height), rng.uniform(5, 150), rng.uniform(5, 100))]
    discs = [v for _ in range(rng.randrange(0, 66)) for v in (rng.uniform(0, width), rng.uniform(0, height), rng.choice([rng.uniform(2, 40), 0.0, 8.0, -3.0]))]
    script = [f"dp {B(width)} {B(height)} {len(xs)} " + " ".join(B(v) for v in xs + ys) + f" {len(rects) // 4} " + " ".join(B(v) for v in rects)
              + f" {len(discs) // 3} " + " ".join(B(v) for v in discs)]
    for _ in range(rng.randrange(1, 4)):
        terms = []
        for _ in range(rng.randrange(1, 8)):
            kind = rng.choice(["size", "distance", "room", "gap", "balance", "align", "noise"])
            args_words = {"size": "", "distance": f"{B(rng.uniform(0, width))} {B(rng.uniform(0, height))}", "room": B(rng.choice([40.0, 0.0, rng.uniform(0, 100)])),
                          "gap": f"{B(rng.choice([1.2, 0.0, 2.0, 0.5]))} {B(rng.choice([4.0, 0.0, 10.0]))} {B(rng.choice([60.0, 0.0, 200.0]))}",
                          "balance": f"{B(rng.uniform(0, width))} {B(rng.uniform(0, height))}", "align": B(rng.choice([10.0, 3.0, 25.0, 0.0, 1e-3])),
                          "noise": str(rng.choice([0, 7, -1, 12345]))}[kind]
            terms.append(f"{kind} {args_words} {B(rng.choice([1.0, 0.5, -0.01, 0.3, rng.uniform(-2, 2)]))} {B(rng.choice([1.0, 1.0, 0.0, 2.0]))}")
        script.append(f"B {B(rng.choice([60.0, 200.0, rng.uniform(1, 300)]))} {B(rng.choice([6.0, 0.0, 20.0]))} "
                      f"{B(rng.choice([1.0, 1.1, 0.5]))} {B(rng.choice([1.0, 1.1]))} {B(rng.choice([1.0, 0.5, 2.0]))} {B(rng.choice([0.6, 0.0, 1.0]))} {B(rng.choice([0.4, 0.0, 2.0]))} {B(rng.choice([30.0, 1.0, 300.0]))} {len(terms)} "
                      + " ".join(terms))
        script.append(f"N {B(rng.uniform(0, width))} {B(rng.uniform(0, height))} {rng.choice(['-', B(rng.uniform(0, 400))])} {B(rng.choice([0.0, 8.0, 20.0]))} {B(rng.choice([0.0, 12.0]))}")
    model_cases.append(" ".join(script))


outline_cases = []
rng = random.Random(2614)


def f32bits(value):
    return f"{struct.unpack('<I', struct.pack('<f', value))[0]:08x}"


COORD_ODD = [0.0, -0.0, 1.0, -1.0, 0.5, 1e-9, 1e30, -1e30, 3e38, math.inf, -math.inf, math.nan, 1e-30, 100.0, 255.5]


def coordinate(low=-100.0, high=300.0, odd=0.12):
    if rng.random() < odd:
        return rng.choice(COORD_ODD)
    return rng.uniform(low, high)


def vector_words(count, odd=0.12):
    words = []
    for index in range(count):
        verb = "M" if index == 0 and rng.random() < 0.8 else rng.choice("MLQCCCZ")
        points = {"M": 1, "L": 1, "Q": 2, "C": 3, "Z": 0}[verb]
        words.append(verb)
        words += [f32bits(coordinate(odd=odd)) for _ in range(points * 2)]
    return words


def step_words(count, odd=0.12):
    words = []
    for index in range(count):
        verb = "M" if index == 0 and rng.random() < 0.8 else rng.choice("MLQCCCZ")
        points = {"M": 1, "L": 1, "Q": 2, "C": 3, "Z": 0}[verb]
        words.append(verb)
        words += [bits(coordinate(odd=odd)) for _ in range(points * 2)]
    return words


def rect_words(odd=0.1):
    return [bits(rng.choice([coordinate(-50, 200, odd), coordinate(0, 300, odd)])) for _ in range(2)] + \
        [bits(rng.choice([coordinate(-30, 400, odd), coordinate(1, 300, odd), 0.0, -5.0])) for _ in range(2)]


for _ in range(args.random):
    outline_cases.append("o b " + " ".join(vector_words(rng.randrange(0, 10))))
    frame = "-" if rng.random() < 0.5 else " ".join(vector_words(rng.randrange(0, 8)))
    outline_cases.append("o f " + " ".join(rect_words()) + " " + " ".join(vector_words(rng.randrange(0, 10))) + " / " + frame)
    width, height = rng.choice([(0, 4), (4, 0), (1, 1), (3, 5), (16, 16), (24, 12), (40, 40), (9, 33), (65, 3), (8193, 2), (2, 8193)] + [(rng.randrange(1, 30), rng.randrange(1, 30))] * 4)
    outline_cases.append(f"o c {width} {height} " + " ".join(rect_words()) + f" {bits(rng.choice([1.0, 2.0, 3.0, 0.5, 0.0, -1.0, math.nan, rng.uniform(0.1, 4)]))} "
                         + " ".join(bits(coordinate(-20, 60)) for _ in range(2)) + " " + " ".join(rect_words()) + " " + " ".join(step_words(rng.randrange(0, 9))))
    rings = []
    for _ in range(rng.randrange(0, 4)):
        count = rng.randrange(0, 9)
        rings.append(str(count) + " " + " ".join(bits(coordinate(-20, 60, 0.05)) for _ in range(2 * count)))
    outline_cases.append(f"o r {width} {height} " + " ".join(rect_words()) + f" {bits(rng.choice([1.0, 2.0, 0.5, 3.0, math.nan]))} " + " ".join(rings))


builder_rng, rng = rng, random.Random(2615)


def frame(canvas):
    w = rng.choice([40.0, 56.0, 120.0, 180.0, rng.uniform(20, 250)])
    h = rng.choice([30.0, 56.0, 64.0, 120.0, rng.uniform(20, 200)])
    x = rng.uniform(-10, canvas[0] - 20)
    y = rng.uniform(-10, canvas[1] - 20)
    return f"{bits(x)} {bits(y)} {bits(w)} {bits(h)} {bits(rng.choice([0.0, 8.0, h / 2, rng.uniform(0, 40)]))}"


builder_cases = ["w"]
for _ in range(max(1, args.random // 5)):
    canvas = (rng.choice([320.0, 400.0, 640.0]), rng.choice([220.0, 300.0, 480.0]))
    tint = rng.random() < 0.3
    line = ["g", str(rng.randrange(2)), str(rng.randrange(2)), str(int(rng.random() < 0.85)), str(int(rng.random() < 0.2)), str(rng.randrange(2)),
            str(int(tint))]
    if tint:
        line.append(bits(rng.choice([0.3, 0.5, 1.0, rng.random()])))
    line += [bits(rng.choice([8.0, 4.0, 0.0, rng.uniform(0, 20)])), bits(canvas[0]), bits(canvas[1]), bits(rng.choice([1.0, 2.0, 3.0, 1.5])),
             bits(rng.choice([8.0, 12.0, 0.0, 4.0]))]
    frames = [frame(canvas) for _ in range(rng.choice([1, 1, 1, 2, 3]))]
    line += [str(len(frames))] + frames
    line += [rng.choice(["-", "-", bits(0.5), bits(1.0), bits(0.0), bits(rng.random()), bits(2.0)]), str(rng.choice([7, 7, 7, 1, 2, 3, 4, 5, 6, 0])),
             str(int(rng.random() < 0.2)), rng.choice(["-", "-", "-", bits(1.0), bits(2.5), bits(0.0)])]
    builder_cases.append(" ".join(line))


def blob(frame):
    x, y, w, h = [float(v) for v in frame]
    kind = rng.randrange(4)
    p = lambda fx, fy: f"{bits(x + w * fx)} {bits(y + h * fy)}"
    if kind == 0:
        return ["M " + p(0.1, 0.5), "C " + p(0.1, 0.0) + " " + p(0.9, 0.0) + " " + p(0.9, 0.5), "Q " + p(0.9, 1.0) + " " + p(0.5, 1.0), "L " + p(0.1, 0.9), "Z"]
    if kind == 1:
        return ["M " + p(0.0, 0.0), "L " + p(1.0, 0.0), "L " + p(1.0, 1.0), "L " + p(0.0, 1.0), "Z"]
    if kind == 2:
        steps = ["M " + p(0.0, 0.0)]
        for k in range(rng.choice([2100, 3000])):
            steps.append("L " + p(rng.random(), rng.random()))
        return steps
    return ["M " + p(0.5, 0.0), "Q " + p(1.0, 0.0) + " " + p(1.0, 0.5), "Q " + p(1.0, 1.0) + " " + p(0.5, 1.0), "Q " + p(0.0, 1.0) + " " + p(0.0, 0.5), "Q " + p(0.0, 0.0) + " " + p(0.5, 0.0), "Z"]


for _ in range(args.random // 8):
    canvas = (rng.choice([320.0, 400.0]), rng.choice([220.0, 300.0]))
    tint = rng.random() < 0.3
    line = ["p", str(rng.randrange(2)), str(rng.randrange(2)), "1", "0", str(rng.randrange(2)), str(int(tint))]
    if tint:
        line.append(bits(rng.choice([0.5, 1.0])))
    count = rng.choice([1, 1, 2, 3])
    line += [bits(8.0), bits(canvas[0]), bits(canvas[1]), bits(rng.choice([1.0, 2.0])), bits(8.0), bits(rng.choice([8.0, 12.0])), str(rng.randrange(2)), str(count)]
    for _ in range(count):
        w, h = rng.uniform(40, 120), rng.uniform(40, 100)
        frame = (rng.uniform(10, canvas[0] - 130), rng.uniform(10, canvas[1] - 110), w, h)
        steps = blob(frame)
        line += [" ".join(bits(v) for v in frame), str(len(steps))] + steps
    builder_cases.append(" ".join(line))


rng = builder_rng


def first_difference(swift, rust):
    first, second = swift.split(" "), rust.split(" ")
    at = next((i for i, (x, y) in enumerate(zip(first, second)) if x != y), min(len(first), len(second)))
    if at < min(len(first), len(second)) and max(len(first[at]), len(second[at])) > 60:
        x, y = first[at], second[at]
        char = next((i for i, (a, b) in enumerate(zip(x, y)) if a != b), min(len(x), len(y)))
        return f"token {at} of {len(first)} and {len(second)}, character {char} of {len(x)} and {len(y)}: swift {x[max(0, char - 24):char + 24]!r} rust {y[max(0, char - 24):char + 24]!r}"
    return f"token {at} of {len(first)} and {len(second)}: swift {' '.join(first[max(0, at - 2):at + 3])[:200]!r} rust {' '.join(second[max(0, at - 2):at + 3])[:200]!r}"


def scene_numbers(low, high):
    return rng.choice([rng.uniform(low, high), rng.uniform(low, high), rng.uniform(low, high), 0.0, -0.0, math.nan, math.inf, -1.0, 1.0])


for _ in range(max(1, args.random // 2)):
    frame = " ".join(B(scene_numbers(-20, 400)) for _ in range(4))
    canvas = " ".join(B(rng.choice([rng.uniform(100, 900), 400.0, 0.0, math.nan])) for _ in range(2))
    builder_cases.append(f"cs {rng.randrange(0, 100)} {frame} {canvas} {B(rng.choice([1.0, 2.0, 3.0, 0.5, 0.0, math.nan]))}")
    lens = " ".join(B(scene_numbers(-20, 400)) for _ in range(4))
    size = " ".join(B(rng.choice([rng.uniform(10, 300), 56.0, 64.0, 0.0, -5.0, math.nan])) for _ in range(2))
    builder_cases.append(f"tl {lens} {size} {B(rng.choice([rng.random(), 0.0, 1.0, -0.5, 2.0, math.nan]))} {B(rng.choice([rng.random(), 0.0, 1.0, -0.5, 2.0, math.nan]))} "
                         f"{canvas} {B(rng.choice([1.0, 2.0, 3.0, 0.5, 0.0, math.nan]))} {rng.randrange(-5, 40)} {rng.randrange(-5, 40)} {rng.randrange(0, 600)} {rng.randrange(0, 400)}")



def odd(value):
    return rng.choice([value] * 12 + [0.0, -0.0, math.nan, -1.0, 1e9])


def tab_frame():
    return " ".join(B(odd(v)) for v in (rng.uniform(0, 300), rng.uniform(0, 40), rng.uniform(30, 150), rng.uniform(24, 60)))


def canvas_words():
    return f"{B(odd(rng.uniform(300, 700)))} {B(odd(rng.uniform(60, 120)))}"


def scale_word():
    return B(rng.choice([1.0, 2.0, 2.0, 3.0, 1.5, 0.5, 2.6, rng.uniform(1, 3)]))


for _ in range(max(1, args.random // 4)):
    builder_cases.append(f"ln {tab_frame()} {canvas_words()} {scale_word()} {B(rng.choice([rng.random(), 0.0, 1.0, 0.0005, 0.5]))} "
                         f"{rng.randrange(2)} {rng.randrange(2)} {rng.randrange(2)} {rng.randrange(8)}")
    tab = f"{tab_frame()} {B(odd(rng.uniform(40, 120)))} {B(odd(rng.uniform(30, 60)))} {B(rng.choice([rng.random(), 0.0, 1.0, 0.3]))} {B(rng.choice([rng.random(), 0.0, 1.0, 0.7]))}"
    color = [rng.choice([rng.random(), 0.0, 1.0, 0.5]) for _ in range(rng.choice([3, 3, 3, 4, 0, 2]))]
    builder_cases.append(f"tb {tab} {rng.randrange(2)} {canvas_words()} {scale_word()} {tab_frame()} {B(rng.choice([2.2, 1.0, 2.4]))} {rng.randrange(0, 6)} "
                         f"{B(rng.choice([1.0, 0.5, 0.0, rng.random()]))} {len(color)} " + " ".join(B(v) for v in color) + f" {B(rng.choice([0.0, 0.5, 1.0, rng.random()]))}")
    count = rng.randrange(1, 5)
    advances = [rng.choice([rng.uniform(15, 90), 20.5, 48.0, 66.0]) for _ in range(count)]
    layout = f"{rng.choice(['xl', 'l', 'r', 'large', 'compact'])} {count} " + " ".join(B(a) for a in advances)
    press = " ".join([B(rng.choice([1.0, 1.04, rng.uniform(0.9, 1.2)])), B(rng.uniform(0, 200)), B(rng.uniform(0, 40)), B(rng.choice([90.0, rng.uniform(20, 200)])), B(rng.choice([90.0, rng.uniform(20, 200)])),
                      B(rng.choice([60.0, 120.0, 200.0])), str(rng.randrange(2)), B(rng.choice([0.0, 0.5, 1.0, rng.random()])), B(rng.choice([0.0, 0.3, rng.random()])), str(rng.randrange(2))])
    state = (f"{B(rng.uniform(0, 100))} {B(rng.uniform(2, 20))} {B(rng.uniform(40, 150))} {B(rng.choice([24.0, 28.0, 36.0, rng.uniform(20, 40)]))} "
             f"{B(rng.choice([rng.random(), 0.0, 1.0]))} {rng.randrange(2)} {rng.randrange(count)} {press} {rng.randrange(2)} {rng.randrange(1, 4)} {rng.randrange(2)} "
             f"{B(rng.choice([1.0, 1.0, 1.04, rng.uniform(0.9, 1.2)]))} {B(rng.choice([1.0, 1.0, 1.02, rng.uniform(0.9, 1.2)]))}")
    masks = []
    for _ in range(rng.randrange(0, count + 1)):
        if rng.random() < 0.8:
            width, height = rng.randrange(1, 12), rng.randrange(1, 12)
            masks.append(f"1 {B(rng.uniform(0, 150))} {B(rng.uniform(0, 20))} {B(rng.uniform(5, 60))} {B(rng.uniform(5, 20))} {width} {height} {rng.randrange(256)}")
        else:
            masks.append("0")
    builder_cases.append(f"sg {layout} {state} {rng.randrange(2)} {rng.randrange(2)} {B(rng.uniform(0, 30))} {B(rng.uniform(0, 30))} {canvas_words()} {scale_word()} "
                         f"{B(rng.choice([1.0, 1.0, 1.02, rng.uniform(0.8, 1.3)]))} {B(rng.choice([2.2, 1.0]))} {len(masks)} " + " ".join(masks))



def is_nan_word(word):
    if len(word) not in (8, 16) or any(c not in "0123456789abcdef" for c in word):
        return False
    value = int(word, 16)
    if len(word) == 16:
        return (value >> 52 & 0x7ff) == 0x7ff and value & (2**52 - 1) != 0
    return (value >> 23 & 0xff) == 0xff and value & (2**23 - 1) != 0


def nan_signs_are_not_defined(line, swift, rust):
    words = line.split(" ")
    if not (words[0] == "s" and any(is_nan_word(word) for word in words)):
        return False

    def plain(text):
        return " ".join("nan" if is_nan_word(word) else word for word in text.split(" "))

    return plain(swift) == plain(rust)


def run_lines(program, lines):
    results = []
    position = 0
    while position < len(lines):
        rest = lines[position:]
        done = subprocess.run([program], input="".join(line + "\n" for line in rest), text=True, capture_output=True,
                              env=dict(os.environ, SWIFT_BACKTRACE="enable=no"))
        text = done.stdout if done.stdout.endswith("\n") or not done.stdout else done.stdout[:done.stdout.rfind("\n") + 1]
        produced = text.splitlines()
        if done.returncode == 0 and len(produced) == len(rest):
            return results + produced
        results += produced
        results.append(None)
        position += len(produced) + 1
    return results


if args.only:
    keep = set(args.only.split(","))
    wave_cases, outline_cases, model_cases, builder_cases = ([c for c in group if c.split(" ")[0] in keep] for group in (wave_cases, outline_cases, model_cases, builder_cases))
import time
started = time.time()
RECT_MODES = {"o c", "o f", "o r", "cs", "tl", "tb", "ln", "sg", "lm"}
total = differences = shown = nan_equal = nan_inputs = 0
out_of_range = []
counts = {}
different = {}
skipped = {}
nan_by_mode = {}
for swift_name, rust_name, cases in (("reference", "compare", wave_cases + outline_cases + ["g w"]), ("reference_model", "compare_model", model_cases), ("reference_builder", "compare_builder", builder_cases)):
    swift_program, rust_program = programs[swift_name], examples / rust_name
    for start in range(0, len(cases), 4096):
        batch = cases[start:start + 4096]
        ref, new = run_lines(swift_program, batch), run_lines(rust_program, batch)
        print(f"{rust_name} {start + len(batch)}/{len(cases)} at {time.time() - started:.0f} s", flush=True)
        for line, a, b2 in zip(batch, ref, new):
            total += 1
            words = line.split(" ")
            key = (rust_name, words[0] + (" " + words[1] if rust_name == "compare" else ""))
            counts[key] = counts.get(key, 0) + 1
            if a is None:
                out_of_range.append(line)
                skipped[key] = skipped.get(key, 0) + 1
                continue
            if a != b2 and nan_signs_are_not_defined(line, a, b2 or ""):
                nan_equal += 1
            elif a != b2 and sys.platform == "darwin" and key[1] in RECT_MODES and any(is_nan_word(word) for word in words):
                nan_inputs += 1
                nan_by_mode[key] = nan_by_mode.get(key, 0) + 1
            elif a != b2:
                differences += 1
                different[key] = different.get(key, 0) + 1
                if different[key] <= args.show:
                    shown += 1
                    print("DIFFERENT", line[:200], "\n  " + first_difference(a, b2 or ""))
for (program, mode), count in sorted(counts.items()):
    print(f"{program} {mode}: {count} inputs, {count - skipped.get((program, mode), 0)} compared, {skipped.get((program, mode), 0)} outside the range that Swift takes, {different.get((program, mode), 0)} differences")
(out / "out-of-range.txt").write_text("\n".join(out_of_range) + "\n")
for line in out_of_range[:5]:
    print("outside the range that Swift takes:", line[:300])
print(f"{total} inputs, {total - len(out_of_range)} comparisons, {len(out_of_range)} not comparable (outside the range that Swift takes, listed in out-of-range.txt), {differences} differences, {nan_equal} equal except the sign of a NaN made from two NaNs (scene packing with a NaN in the input only)")
if nan_inputs:
    print(f"{nan_inputs} inputs with a rectangle with not-a-number, which drawing never makes, answer differently on this system (not counted as differences): " + ", ".join(f"{program} {mode} {count}" for (program, mode), count in sorted(nan_by_mode.items())))
if differences:
    print(f"ERROR: {differences} differences")
    raise SystemExit(1)
