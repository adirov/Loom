import argparse
import io
import os
import re
import statistics
import subprocess
import sys
import tarfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "bridge"))
import swift_bridge

parser = argparse.ArgumentParser(description="Run the Swift and the Rust glass benchmarks alternately on one core and print the medians.")
parser.add_argument("out", type=Path, help="directory for build products")
parser.add_argument("--runs", type=int, default=3)
parser.add_argument("--core", default=str(min(os.sched_getaffinity(0))), help="core for taskset")
parser.add_argument("--modes", default="panel sdf spring lens disc")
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
env = dict(os.environ, CARGO_TARGET_DIR=str(out / "target"))
swiftc = os.environ.get("SWIFTC", "swiftc")
flags = ["-O", "-j", "6", "-module-cache-path", str(out / "modules"), "-swift-version", "5", "-package-name", "loom", "-enable-testing", *swift_bridge.include(out / "bridge")]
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
    subprocess.run([swiftc, *flags, "-I", out, "-parse-as-library", "-emit-object", "-emit-module", "-module-name", "LoomCore", "-wmo",
                    "-emit-module-path", out / "LoomCore.swiftmodule", *core_sources, "-o", core], check=True, cwd=out)
swift_program = out / "swift-bench"
(out / "main.swift").write_text((crate / "bench.swift").read_text())
subprocess.run([swiftc, *flags, "-I", out, out / "main.swift", *objects, core, *bridge, "-o", swift_program], check=True, cwd=out)
subprocess.run(["cargo", "build", "--release", "--offline", "-j", "6", "--manifest-path", crate / "Cargo.toml", "--example", "bench"], env=env, check=True)
rust_program = out / "target" / "release" / "examples" / "bench"


def run(program, mode):
    done = subprocess.run(["taskset", "-c", args.core, program, mode], capture_output=True, text=True)
    if done.returncode and "affinity" in done.stderr:
        done = subprocess.run([program, mode], capture_output=True, text=True)
    if done.returncode:
        raise SystemExit(f"{program.name} stopped with {done.returncode}: {done.stderr[:400]}")
    rows = {}
    for line in done.stdout.splitlines():
        if "\tmedian_us=" in line:
            name, *fields = line.split("\t")
            rows[name] = dict(field.split("=") for field in fields)
    return rows


results = {"swift": [], "rust": []}
for _ in range(args.runs):
    for mode in args.modes.split():
        results["swift"].append(run(swift_program, mode))
        results["rust"].append(run(rust_program, mode))


def middle(system, name, key):
    values = [float(run[name][key]) for run in results[system] if name in run]
    return statistics.median(values)


print("| work | Swift median us | worst | peak kB | Rust median us | worst | peak kB | times faster |")
print("|---|---|---|---|---|---|---|---|")
for name in dict.fromkeys(name for run in results["swift"] for name in run):
    s, r = middle("swift", name, "median_us"), middle("rust", name, "median_us")
    print(f"| {name} | {s:.4g} | {middle('swift', name, 'worst_us'):.4g} | {middle('swift', name, 'peak_rss_kb'):.0f} | {r:.4g} | {middle('rust', name, 'worst_us'):.4g} | {middle('rust', name, 'peak_rss_kb'):.0f} | {s / r:.1f} |")
