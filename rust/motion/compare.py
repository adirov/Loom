import argparse
import concurrent.futures
import gzip
import os
import re
import subprocess
import sys
import tempfile
from functools import cache
from pathlib import Path

GRAPHICS = "#if canImport(CoreGraphics)\nimport CoreGraphics\n#endif\n"
LINUX = sys.platform == "linux"
LAST_SWIFT_RADIAL = "bafc8765e105830cbe12506c0305a81c8ddf7950"
LAST_SWIFT = "9821549fe3e049309e1ea16ecc552427d45d9340"
PARTS = ["swipe", "momentum", "band", "gesture", "glide", "keyframes", "radial", "linear", "press", "fire"]
WHOLE = ["LoomGeometry/LoomGeometry", "LoomGeometry/CoreGraphicsBridge", "LoomGeometry/Transform3D", "LoomGeometry/PixelPivot",
         "LoomGeometry/RippleGeometry", "LoomGeometry/RadialProgressTrack", "LoomGeometry/RadialProgressRingMotion", "LoomGeometry/RadialProgressGeometry",
         "LoomCoreAnimation/ResidualCurve", "LoomCoreAnimation/Timing", "LoomCore/SegmentCurves", "LoomCore/SwipeMotion",
         "LoomCore/ScrollMomentumModel", "LoomCore/ScrollRubberBandModel", "LoomUI/Portable/ScrollGestureVelocityModel",
         "LoomCore/GlidePlan", "LoomCore/KeyframeSampler", "LoomCore/RadialProgressModel", "LoomCore/LinearProgress",
         "LoomCore/FireTimerTiming"]
CUT = [("", "LoomCore/MetalGlassControls", ["public struct MetalGlassSpring:"]),
       ("", "LoomCore/PointerEvents", ["public struct LoomEventPhase:"]),
       ("", "LoomCore/Motion", ["public struct LoomTimingCurve {", "public struct LoomSpringCurve:"]),
       ("", "LoomCore/PressFeedback", ["public struct LoomPressScale {", "public struct LoomPressFade:", "public struct LoomRippleWave:"]),
       ("struct LoomScrollStretch", "LoomCore/ScrollStretch", ["public struct Track:"]),
       ("enum LoomKeyframeGeometryMath", "LoomCore/KeyframeGeometryMath", ["package static func foldsOffset("]),
       ("enum StrokeTrim", "LoomCore/StrokeTrim", ["public static func keyframe("]),
       ("enum LoomPressFeedback", "LoomCore/PressFeedback",
        ["public static let spring =", "public static let springDuration", "public static let springCurve", "public static let fadeCurve",
         "public static let rippleCurve", "public static func remaining(", "public static func fadeDuration("])]
MEASURED = [("swipe", 3_000_000), ("swipe-layout", 3_000_000), ("momentum", 30_000_000), ("band", 10_000_000), ("gesture", 10_000_000),
            ("glide", 30_000_000), ("glide-plan", 5_000_000), ("glide-samples", 200_000), ("keyframes", 4_000_000),
            ("keyframes-long", 2_000_000), ("keyframes-warp", 150_000), ("radial", 10_000_000), ("radial-frames", 3_000_000),
            ("linear", 4_000_000), ("linear-parts", 10_000_000), ("playback", 30_000_000), ("press", 6_000_000), ("fire", 200_000)]

parser = argparse.ArgumentParser(description="Compare whole movements in Rust and Swift frame by frame to the last bit, then measure one frame.")
parser.add_argument("out", type=Path, help="directory for the Swift reference and the Rust build")
parser.add_argument("--part", choices=PARTS, action="append", help="compare only this model, can be repeated")
parser.add_argument("--cases", type=int, default=20_000, help="random movements for each model")
parser.add_argument("--first", type=int, default=0, help="number of the first movement")
parser.add_argument("--checks", action="store_true", help="build the Rust side with overflow checks and debug assertions")
parser.add_argument("--measure", action="store_true", help="measure one frame of each model instead of comparing (CPU time only on Linux)")
arguments = parser.parse_args()
crate = Path(__file__).resolve().parent
out = arguments.out.resolve()
swift_program, rust_target = out / "swift/reference", out / ("checked" if arguments.checks else "target")
rust_program = rust_target / "release/examples/compare"


def declaration(text, start):
    place = text.index(start)
    line = text.index("\n", place)
    depth = text.count("{", place, line) - text.count("}", place, line)
    while depth > 0:
        end = text.index("\n", line + 1)
        depth += text.count("{", line, end) - text.count("}", line, end)
        line = end
    return text[place:line] + "\n"


def without_modules(text):
    return re.sub(r"^(@_exported )?import Loom\w+\n", "", text, flags=re.M)


def source(name):
    revision = LAST_SWIFT_RADIAL if name in ("LoomGeometry/RadialProgressTrack", "LoomGeometry/RadialProgressRingMotion", "LoomCore/RadialProgressModel") else LAST_SWIFT
    return subprocess.check_output(["git", "show", f"{revision}:Sources/{name}.swift"], cwd=crate, text=True)


@cache
def build_reference():
    folder = swift_program.parent
    folder.mkdir(parents=True, exist_ok=True)
    files = []
    for name in WHOLE:
        files.append(folder / f"{name.replace('/', '-')}.swift")
        files[-1].write_text(GRAPHICS + without_modules(source(name)))
    cut = GRAPHICS + "import Foundation\n\n"
    for owner, name, starts in CUT:
        text = source(name)
        found = "\n".join(declaration(text, start) for start in starts)
        for start in re.findall(r"^ *public (?:init|func).*: Element\b.*$", found, flags=re.M):
            found = found.replace(declaration(found, start), "")
        cut += f"{owner} {{\n{found}}}\n\n" if owner else found + "\n"
    files.append(folder / "cut.swift")
    files[-1].write_text(cut)
    for name in ["support", "cases", "measure", "main"]:
        files.append(folder / f"{name}.swift")
        files[-1].write_text(GRAPHICS + (crate / f"reference/{name}.swift").read_text())
    subprocess.run([os.environ.get("SWIFTC", "swiftc"), "-O", "-wmo", "-suppress-warnings", "-package-name", "loom",
                    "-module-name", "reference", *files, "-o", swift_program], check=True)


def build():
    checks = {"CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS": "true", "CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS": "true"} if arguments.checks else {}
    subprocess.run(["cargo", "build", "--quiet", "--release", "--offline", "-j", "4", "--manifest-path", crate / "Cargo.toml", "--example", "compare"],
                   env=os.environ | checks | {"CARGO_TARGET_DIR": str(rust_target)}, check=True)


def answers(program, *options):
    if program == swift_program:
        if len(options) == 3 and options[0] in ("swipe", "momentum", "glide", "linear"):
            part, first, count = options
            with gzip.open(crate / f"reference/{part}.txt.gz", "rt") as recording:
                rows = recording.read().splitlines()
            if 0 <= first <= first + count <= len(rows):
                return rows[first:first + count]
        build_reference()
    run = subprocess.run([program, *map(str, options)], text=True, capture_output=True)
    if run.returncode == 3:
        language = "Swift" if program == swift_program else "Rust"
        raise SystemExit(f"{options[0]}: movement {run.stderr.strip()} does not end in {language}")
    if run.returncode:
        raise SystemExit(f"{options[0]}: {run.stderr}")
    return run.stdout.splitlines()


def both(pool, *options):
    return pool.map(lambda program: answers(program, *options), (swift_program, rust_program))


def compare(pool, part):
    swift, rust = both(pool, part, arguments.first, arguments.cases)
    if len(swift) != arguments.cases or len(rust) != arguments.cases:
        raise SystemExit(f"{part}: a version stopped too early")
    for expected, actual in zip(swift, rust):
        if expected != actual:
            number = expected.split()[0]
            old, new = both(pool, part, number, 1, "loud")
            frame = "before the first frame"
            for before, after in zip(old, new):
                if before.startswith("frame"):
                    frame = before
                if before != after:
                    raise SystemExit(f"{part}: movement {number}, {frame}\nSwift: {before}\nRust:  {after}")
            raise SystemExit(f"{part}: movement {number}\nSwift: {expected}\nRust:  {actual}")
    frames, values, rests, restless, endless, shortened = (sum(int(line.split()[column]) for line in swift) for column in range(2, 8))
    refused = sum(int(line.split()[5]) for line in swift if line.split()[1] == "0")
    print(f"{part:<10} {len(swift):>7} movements {frames:>10} frames {values:>12} values, no difference; "
          f"{rests} ended and stayed still, {restless} did not ({refused} of them with broken numbers), "
          f"{endless} have no end, {shortened} lists of keys cut after a minute", flush=True)


def cost(program: Path, name: str, count: int) -> tuple[float, float | None, float | None, float]:
    command = [program, "measure", name, str(count)]
    if not LINUX:
        command = ["/usr/bin/time", "-l", *command]
    with tempfile.TemporaryFile("w+") as report:
        with subprocess.Popen(command, text=True, stdout=subprocess.PIPE, stderr=report) as run:
            output = run.stdout.read()
            _, status, usage = os.wait4(run.pid, 0)
            run.returncode = os.waitstatus_to_exitcode(status)
        report.seek(0)
        text = report.read()
    if run.returncode:
        raise SystemExit(f"{name}: {program} exited with status {run.returncode}\n{text.strip()}".rstrip())
    total = float(output)
    if LINUX:
        return usage.ru_utime * 1e9, None, None, total
    cycles, memory = (float(re.search(rf"(\d+)\s+{label}", text)[1]) for label in ("cycles elapsed", "peak memory footprint"))
    return usage.ru_utime * 1e9, cycles, memory, total


def frame_costs(name, count):
    runs, starts = {swift_program: [], rust_program: []}, {swift_program: [], rust_program: []}
    for _ in range(7):
        for program in runs:
            runs[program].append(cost(program, name, count))
            starts[program].append(cost(program, name, 1))
    for program, own in runs.items():
        nanoseconds = (min(run[0] for run in own) - min(run[0] for run in starts[program])) / count
        if LINUX:
            yield nanoseconds, None, None, own[0][3]
        else:
            cycles = (min(run[1] for run in own) - min(run[1] for run in starts[program])) / count
            yield nanoseconds, cycles, min(run[2] for run in own), own[0][3]


def measure():
    print("model            Swift ns   Rust ns  Swift cycles  Rust cycles  times   Swift KB  Rust KB")
    for name, count in MEASURED:
        old, new = frame_costs(name, count)
        if abs(old[3] - new[3]) > 1e-9 * abs(old[3]):
            raise SystemExit(f"{name}: the measured frames differ, {old[3]} and {new[3]}")
        if LINUX:
            details = f"{'-':>13} {'-':>12} {'-':>6} {'-':>10} {'-':>8}"
        else:
            details = f"{old[1]:>13.0f} {new[1]:>12.0f} {old[1] / new[1]:>6.2f} {old[2] / 1024:>10.0f} {new[2] / 1024:>8.0f}"
        print(f"{name:<15} {old[0]:>9.1f} {new[0]:>9.1f} {details}", flush=True)


build()
if arguments.measure:
    build_reference()
    measure()
else:
    with concurrent.futures.ThreadPoolExecutor(2) as workers:
        for part in arguments.part or PARTS:
            compare(workers, part)
