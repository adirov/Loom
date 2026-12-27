import argparse
import os
from pathlib import Path
from statistics import median
import subprocess
import sys
import tempfile

parser = argparse.ArgumentParser(description="Compare whole Loom3D frames and ASCII buffers with the Swift renderer.")
parser.add_argument("out", type=Path, help="scratch directory for the release builds")
parser.add_argument("--cases", type=int, default=2048, help="number of seeded pictures in addition to fixed cases")
parser.add_argument("--save", type=Path, help="save the scene stream including Swift pixels")
parser.add_argument("--replay", type=Path, help="compare a saved stream without building Swift")
parser.add_argument("--bench", type=int, metavar="RUNS", help="also take medians of this many timed draws per case")
parser.add_argument("--rounds", type=int, default=1, help="interleave benchmark rounds and take the median of medians")
args = parser.parse_args()
if not 1 <= args.rounds <= 99 or args.cases < 0 or (args.bench is not None and not 1 <= args.bench <= 1000):
    parser.error("invalid case or benchmark count")
if args.replay and (args.bench or args.save):
    parser.error("--replay is not compatible with --bench or --save")

crate = Path(__file__).resolve().parent
root = crate.parents[1]
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
exe = ".exe" if os.name == "nt" else ""
reference = out / ("reference" + exe)
probe = out / ("bench" + exe)
rust = out / "target" / "release" / "examples" / ("raster_compare" + exe)


def write_changed(path, content):
    if not path.exists() or path.read_text(encoding="utf-8") != content:
        path.write_text(content, encoding="utf-8")


def build_reference():
    sources = root / "Sources"
    modules = out / "modules"
    modules.mkdir(exist_ok=True)
    bridge = root / "rust" / "bridge" / "include"
    subprocess.run(["cargo", "build", "--release", "-p", "loom-bridge", "--target-dir", out / "target"],
                   cwd=crate, check=True)
    library = out / "target" / "release" / ("loom_bridge.lib" if os.name == "nt" else "libloom_bridge.a")
    libraries = []
    if os.name == "nt":
        libraries = ["-lntdll", "-luserenv", "-lws2_32", "-ldbghelp"]
    elif sys.platform.startswith("linux"):
        libraries = ["-lpthread", "-ldl", "-lm"]
    swiftc = ["swiftc", "-O", "-wmo", "-j", "8", "-package-name", "loom", "-I", modules, "-I", bridge]
    objects = []

    def compile_module(name, files, destination=modules):
        module = destination / (name + ".swiftmodule")
        obj = destination / (name + ".o")
        dependencies = [*files, *objects]
        if name in ("LoomDeformables", "Loom3DPhysics"):
            dependencies.append(bridge / "module.modulemap")
            dependencies.extend(bridge.glob("*.h"))
        if not obj.exists() or not module.exists() or any(p.stat().st_mtime > obj.stat().st_mtime for p in dependencies):
            listing = destination / (name + ".rsp")
            write_changed(listing, "".join('"' + p.as_posix() + '"\n' for p in files))
            subprocess.run(swiftc + ["-module-name", name, "-enable-testing", "-parse-as-library",
                                     "-emit-module", "-emit-module-path", module, "-emit-object",
                                     "-o", obj, "@" + str(listing)], check=True)
        return obj

    for name in ("LoomPortableSIMD", "LoomSIMD", "LoomGeometry", "LoomCoreAnimation", "LoomGame", "LoomWireBytes",
                 "LoomCore", "LoomDeformables", "LoomModelPayload", "Loom3DPhysics"):
        files = sorted((sources / name).rglob("*.swift"))
        if name == "LoomSIMD":
            exported = modules / "LoomSIMD.swift"
            write_changed(exported, "@_exported import LoomPortableSIMD\n")
            files = [exported if f.name == exported.name else f for f in files]
        objects.append(compile_module(name, files))
    ui = sources / "LoomUI" / "Portable"
    protocol = (ui / "ImageSource.swift").read_text(encoding="utf-8")
    start = protocol.index("public protocol LoomModelAssetSource:")
    declaration = protocol[start:protocol.index("\n}", start) + 2]
    interface = modules / "ModelAssetSource.swift"
    write_changed(interface, "import Foundation\n" + declaration + "\n")
    objects.append(compile_module("LoomUI", [ui / "AudioHooks.swift", ui / "PortablePNG.swift",
                                             ui / "ShaderTextureSpec.swift", interface]))

    def link(target, renderer, flags):
        driver = crate / "reference.swift"
        if not target.exists() or any(p.stat().st_mtime > target.stat().st_mtime for p in (driver, renderer, library, *objects)):
            subprocess.run(["swiftc", *flags, *swiftc[1:], driver, renderer, *objects, library,
                            *libraries, "-o", target], check=True)

    inputs = sources / "Loom3D" / "Portable"
    files = sorted(inputs.glob("*.swift"))
    plain = compile_module("Loom3D", files)
    link(reference, plain, [])
    if not args.bench:
        return

    source = inputs / "SceneRaster3D.swift"
    original = source.read_text(encoding="utf-8")
    modified = original.replace("private var frame = RasterFrame3D()", "var forcedLanes: Int?\n    private var frame = RasterFrame3D()")
    modified = modified.replace("let count = max(1, min(bands, cores,", "let count = forcedLanes ?? max(1, min(bands, cores,")
    if modified.count("forcedLanes") != 2:
        raise RuntimeError("Swift lane selection changed")
    copy = out / source.name
    write_changed(copy, modified)
    files[files.index(source)] = copy
    obj = compile_module("Loom3D", files, out)
    link(probe, obj, ["-I", out, "-D", "FORCE_LANES"])


def benchmark(runs):
    print("scene size lanes swift_ms scoped_ms pooled_ms pooled_speedup swift_bytes scoped_bytes pooled_bytes")
    for scene in ("simple", "heavy", "simple-turn", "heavy-turn"):
        mode = ["turn"] if scene.endswith("-turn") else []
        for width, height in ((320, 240), (800, 600), (1920, 1080)):
            case = [str(width), str(height), scene]
            data = subprocess.check_output([reference, "scene", *case])
            for lanes in ("1", "6"):
                if data != subprocess.check_output([probe, "scene", *case, lanes]):
                    raise RuntimeError(f"Swift pixels changed with {lanes} lanes in {case}")
                commands = [
                    ([probe, "bench", *case, lanes, str(runs)], None),
                    ([rust, "bench", lanes, str(runs), *mode], data),
                    ([rust, "pool", lanes, str(runs), *mode], data),
                ]
                times = [[], [], []]
                memory = [0, 0, 0]
                for cycle in range(args.rounds):
                    for offset in range(len(commands)):
                        index = (cycle + offset) % len(commands)
                        cmd, stream = commands[index]
                        ns, retained = map(int, subprocess.check_output(cmd, input=stream).split())
                        times[index].append(ns)
                        memory[index] = max(memory[index], retained)
                swift_ns, rust_ns, pool_ns = map(median, times)
                swift_bytes, rust_bytes, pool_bytes = memory
                print(f"{scene} {width}x{height} {lanes} {swift_ns/1e6:.3f} {rust_ns/1e6:.3f} "
                      f"{pool_ns/1e6:.3f} {swift_ns/pool_ns:.2f} {swift_bytes} {rust_bytes} {pool_bytes}", flush=True)


if not args.replay:
    build_reference()
subprocess.run(["cargo", "build", "--release", "-j", "8", "--example", "raster_compare", "-p", "loom-raster-3d",
                "--target-dir", out / "target"], cwd=crate, check=True)
if args.replay:
    with args.replay.open("rb") as stream:
        subprocess.run([rust], stdin=stream, check=True)
else:
    with args.save.open("w+b") if args.save else tempfile.TemporaryFile(dir=out) as stream:
        strengths = ["1", "inf", "-inf", "nan", "-0", "0", "2"]
        subprocess.run([reference, "compare", str(args.cases), *strengths, "--padded-terrain", "--panel-limits"], stdout=stream, check=True)
        stream.seek(0)
        subprocess.run([rust], stdin=stream, check=True)
if args.bench:
    benchmark(args.bench)
