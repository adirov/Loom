import argparse
import os
import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import BinaryIO

HERE = Path(__file__).resolve().parent
EXPECTED_FIELD_COUNTS = {
    "smoke": 20,
    "terrain": 1639,
    "primitives": 881,
    "particles": 1096,
    "rules": 2051,
    "rig": 1107,
}
DOMAINS = tuple(EXPECTED_FIELD_COUNTS)
SWIFT_MODULES = (
    "Loom3D",
    "Loom3DPhysics",
    "LoomCore",
    "LoomCoreAnimation",
    "LoomDeformables",
    "LoomGame",
    "LoomGeometry",
    "LoomLayoutPlans",
    "LoomModelPayload",
    "LoomNavigation",
    "LoomPortableSIMD",
    "LoomSIMD",
    "LoomSpelling",
    "LoomUI",
    "LoomWireBytes",
)
HEADER = struct.Struct("<HI")
WORD = struct.Struct("<I")
CHUNK_WORDS = 256 * 1024
EXECUTABLE_SUFFIX = ".exe" if os.name == "nt" else ""
OBJECT_SUFFIXES = (".obj", ".o") if os.name == "nt" else (".o", ".obj")


def build_rust(build: Path) -> Path:
    configured_target = os.environ.get("CARGO_TARGET_DIR")
    target = Path(configured_target).resolve() if configured_target else build / "target"
    subprocess.run(
        [
            "cargo",
            "build",
            "--manifest-path",
            HERE.parent / "Cargo.toml",
            "--offline",
            "--locked",
            "--release",
            "--package",
            "loom-terrain-particles",
            "--example",
            "compare",
            "--target-dir",
            target,
        ],
        check=True,
    )
    return target / "release" / "examples" / f"compare{EXECUTABLE_SUFFIX}"


def swift_objects(products: Path, module: str) -> list[Path]:
    for suffix in OBJECT_SUFFIXES:
        combined = products / f"{module}{suffix}"
        if combined.is_file():
            return [combined]
    objlib = sorted(
        path
        for path in (products / f"{module}.objlib").glob("*")
        if path.suffix in OBJECT_SUFFIXES and path.is_file()
    )
    if objlib:
        return objlib
    return sorted(
        path
        for path in (products / f"{module}.build").glob("*")
        if path.suffix in OBJECT_SUFFIXES and path.is_file()
    )


def swift_module_map(products: Path) -> Path:
    swiftpm = products / "Loom2DAtomics.build" / "module.modulemap"
    if swiftpm.is_file():
        return swiftpm
    intermediates = products.parent.parent / "Intermediates.noindex"
    platform = products.name.partition("-")[2] or "macosx"
    candidate = intermediates / f"GeneratedModuleMaps-{platform}" / "Loom2DAtomics.modulemap"
    if candidate.is_file():
        return candidate
    maps = sorted(intermediates.glob("GeneratedModuleMaps*/Loom2DAtomics.modulemap"))
    if len(maps) == 1:
        return maps[0]
    raise ValueError("Specify the path to Loom2DAtomics.modulemap with --swift-module-map")


def swift_library(tree: Path, variable: str, name: str) -> list[str | Path]:
    configured = os.environ.get(variable)
    directory = Path(configured).resolve() if configured else tree / "rust" / "target" / "release"
    return ["-L", directory, f"-l{name}"]


def build_swift(
    tree: Path, products: Path, module_map: Path | None, build: Path, build_bench: bool
) -> Path:
    if not (tree / "Package.swift").is_file():
        raise ValueError(f"{tree} does not contain Loom's Package.swift")
    physics_include = tree / "rust" / "physics-ffi" / "c" / "include"
    bridge_include = tree / "rust" / "bridge" / "include"
    terrain_bridge = (bridge_include / "loom_terrain_particles.h").is_file()
    shared_physics = (bridge_include / "loom_physics.h").is_file()
    separate_physics = (physics_include / "module.modulemap").is_file()
    legacy = not shared_physics and not separate_physics
    targets = SWIFT_MODULES
    if legacy:
        targets += ("LoomWorkers", "Loom2DAtomics")
        module_map = module_map or swift_module_map(products)
    if terrain_bridge or shared_physics:
        targets += ("LoomBridge",)
    objects: list[Path] = []
    for module in targets:
        module_objects = swift_objects(products, module)
        if not module_objects:
            raise ValueError(f"No Swift objects for {module} in {products}")
        objects.extend(module_objects)
    if separate_physics:
        objects.extend(swift_objects(products, "CLoomPhysics"))
    if sys.platform == "darwin":
        for module in ("LoomAtomic", "LoomCoreAnimationCA", "LoomGlassHosting"):
            objects.extend(swift_objects(products, module))
    modules_dir = products / "Modules"
    compiler_args: list[str | Path] = [
        "-O",
        "-whole-module-optimization",
        "-I",
        products,
        "-package-name",
        "loom" if sys.platform == "linux" or modules_dir.is_dir() else "Loom",
        "-module-cache-path",
        build / "modules",
    ]
    if modules_dir.is_dir():
        compiler_args.extend(["-I", modules_dir])
    if module_map is not None:
        if not module_map.is_file():
            raise ValueError(f"Swift module map not found: {module_map}")
        compiler_args.extend(["-Xcc", f"-fmodule-map-file={module_map}"])
    if separate_physics:
        compiler_args.extend(["-I", physics_include])
    if terrain_bridge or shared_physics:
        compiler_args.extend(["-I", bridge_include])
    if terrain_bridge:
        compiler_args.append("-DLOOM_TERRAIN_BRIDGE")
    link_args: list[str | Path] = [*objects]
    if separate_physics:
        link_args.extend(swift_library(tree, "LOOM_PHYSICS_LIBRARY", "loom_physics_ffi"))
    if shared_physics:
        if sys.platform == "linux" and os.environ.get("LOOM_HOST_LIBRARY"):
            link_args.extend(swift_library(tree, "LOOM_HOST_LIBRARY", "loom_gpui"))
        else:
            link_args.extend(swift_library(tree, "LOOM_RUST_LIBRARY", "loom_bridge"))
    elif terrain_bridge:
        link_args.extend(swift_library(tree, "LOOM_BRIDGE_LIBRARY", "loom_bridge"))
    if not legacy and sys.platform == "win32":
        link_args.extend(["-lws2_32", "-luserenv", "-lntdll", "-lbcrypt"])
        if terrain_bridge or shared_physics:
            link_args.append("-ldbghelp")
    output = build / f"swift-compare{EXECUTABLE_SUFFIX}"
    sources = ("main", "Terrain", "Primitives", "Particles", "Rules", "Rig")
    probes = (
        [tree / "Tests" / "Loom3DPortableTests" / "ParticleFlightProbe.swift"]
        if terrain_bridge
        else []
    )
    run_swiftc(
        tree,
        build,
        [
            *compiler_args,
            *(HERE / "reference" / f"{name}.swift" for name in sources),
            *probes,
            *link_args,
            "-o",
            output,
        ],
    )
    if build_bench:
        benchmark_crate = tree / "rust" / "terrain-particles" if terrain_bridge else HERE
        run_swiftc(
            tree,
            build,
            [
                *compiler_args,
                "-parse-as-library",
                benchmark_crate / "reference" / "Bench.swift",
                *link_args,
                "-o",
                build / f"swift-bench{EXECUTABLE_SUFFIX}",
            ],
        )
    return output


def run_swiftc(tree: Path, build: Path, arguments: list[str | Path]) -> None:
    compiler = os.environ.get("SWIFTC", "swiftc")
    if sys.platform in {"win32", "darwin"}:

        def quote(argument: str | Path) -> str:
            if sys.platform == "win32":
                return subprocess.list2cmdline([str(argument)])
            escaped = str(argument).replace("\\", "\\\\").replace('"', '\\"')
            return f'"{escaped}"'

        with tempfile.TemporaryDirectory(dir=build, prefix="swiftc-") as directory:
            response = Path(directory) / "args.rsp"
            response.write_text(
                "".join(quote(argument) + "\n" for argument in arguments),
                encoding="utf-8",
                newline="\n",
            )
            subprocess.run([compiler, f"@{response}"], cwd=tree, check=True)
    else:
        subprocess.run([compiler, *arguments], cwd=tree, check=True)


def capture(binary: Path, args: list[str], output: BinaryIO, label: str) -> None:
    process = subprocess.run(
        [binary, *args], check=False, stdout=output, stderr=subprocess.PIPE, timeout=120
    )
    if process.returncode:
        stderr = process.stderr.decode("utf-8", errors="replace").strip()
        raise ValueError(f"{label} exited with code {process.returncode}\n{stderr}".rstrip())
    output.seek(0)


def read_exact(stream: BinaryIO, size: int, label: str) -> bytes:
    data = stream.read(size)
    if len(data) != size:
        raise ValueError(f"{label}: unexpected end of stream")
    return data


def read_field(stream: BinaryIO, label: str) -> tuple[str, int] | None:
    name_size, count = HEADER.unpack(read_exact(stream, HEADER.size, label))
    if not name_size:
        if count or stream.read(1):
            raise ValueError(f"{label}: invalid end of stream")
        return None
    return read_exact(stream, name_size, label).decode("utf-8"), count


def compare(swift: BinaryIO, rust: BinaryIO, expected: tuple[str, ...]) -> tuple[int, int]:
    for stream, label in ((swift, "Swift"), (rust, "Rust")):
        if read_exact(stream, 4, label) != b"LTP1":
            raise ValueError(f"{label}: invalid protocol version")
    seen: set[str] = set()
    domains: list[str] = []
    field_counts = dict.fromkeys(expected, 0)
    total = 0
    while True:
        left = read_field(swift, "Swift")
        right = read_field(rust, "Rust")
        if left is None and right is None:
            break
        if left is None:
            raise ValueError(f"Missing field in Swift: {right}")
        if right is None:
            raise ValueError(f"Missing field in Rust: {left}")
        name, count = left
        if name != right[0]:
            raise ValueError(f"Expected field {name} from Swift, found {right[0]} in Rust")
        if count != right[1]:
            raise ValueError(f"{name}: Swift length {count}, Rust length {right[1]}")
        domain, _, field = name.partition(".")
        if name in seen or domain not in expected or not field:
            raise ValueError(f"{name}: duplicate or invalid field")
        if not domains or domain != domains[-1]:
            domains.append(domain)
        seen.add(name)
        field_counts[domain] += 1
        total += count
        for offset in range(0, count, CHUNK_WORDS):
            size = min(count - offset, CHUNK_WORDS) * WORD.size
            swift_bytes = read_exact(swift, size, f"Swift {name}")
            rust_bytes = read_exact(rust, size, f"Rust {name}")
            if swift_bytes != rust_bytes:
                pairs = zip(
                    WORD.iter_unpack(swift_bytes), WORD.iter_unpack(rust_bytes), strict=True
                )
                for index, ((swift_word,), (rust_word,)) in enumerate(pairs, offset):
                    if swift_word != rust_word:
                        raise ValueError(
                            f"{name}[{index}]: Swift 0x{swift_word:08x}, Rust 0x{rust_word:08x}"
                        )
    if tuple(domains) != expected:
        raise ValueError(f"Expected domain order {', '.join(expected)}, found {', '.join(domains)}")
    for domain in expected:
        required = EXPECTED_FIELD_COUNTS[domain]
        if field_counts[domain] != required:
            raise ValueError(f"{domain}: expected {required} fields, found {field_counts[domain]}")
    return len(seen), total


def save_reference(stream: BinaryIO, destination: Path) -> None:
    stream.seek(0)
    with tempfile.TemporaryDirectory(dir=destination.parent, prefix=".compare-save-") as directory:
        staged = Path(directory) / "reference.ltp1"
        with staged.open("xb") as saved:
            shutil.copyfileobj(stream, saved, CHUNK_WORDS * WORD.size)
            saved.flush()
            os.fsync(saved.fileno())
        os.link(staged, destination)


def main() -> int:
    parser = argparse.ArgumentParser(description="Compare complete Swift and Rust results.")
    reference = parser.add_mutually_exclusive_group(required=True)
    reference.add_argument("--swift", type=Path, help="path to a prebuilt Swift driver")
    reference.add_argument(
        "--swift-products",
        type=Path,
        help="products directory from swift test -c release in the selected Loom checkout",
    )
    reference.add_argument(
        "--replay",
        type=Path,
        metavar="PATH",
        help="compare a saved Swift stream without running Swift. Use the same --domain, "
        "platform and math library version (libm). Save a new stream after changing Swift sources",
    )
    parser.add_argument(
        "--save", type=Path, metavar="PATH", help="save a verified Swift stream to a new file"
    )
    parser.add_argument(
        "--swift-tree", type=Path, help="Loom checkout used to build --swift-products"
    )
    parser.add_argument("--swift-module-map", type=Path, help="path to Loom2DAtomics.modulemap")
    parser.add_argument("--rust", type=Path, help="path to a prebuilt Rust driver")
    parser.add_argument("--build-dir", type=Path, help="reusable build directory")
    parser.add_argument(
        "--build-bench", action="store_true", help="also build swift-bench in --build-dir"
    )
    parser.add_argument("--domain", choices=DOMAINS, help="compare a single domain")
    args = parser.parse_args()
    if args.replay and args.save:
        parser.error("--save cannot be combined with --replay")
    if args.build_bench and (args.swift_products is None or args.build_dir is None):
        parser.error("--build-bench requires --swift-products and --build-dir")
    domains = (args.domain,) if args.domain else DOMAINS
    selection = ["--domain", args.domain] if args.domain else []
    try:
        work = args.build_dir.resolve() if args.build_dir else None
        if work:
            work.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=work, prefix="compare-") as temporary:
            build = work or Path(temporary)
            swift = None
            if not args.replay:
                swift = (
                    args.swift.resolve()
                    if args.swift
                    else build_swift(
                        (args.swift_tree or HERE.parents[1]).resolve(),
                        args.swift_products.resolve(),
                        args.swift_module_map.resolve() if args.swift_module_map else None,
                        build,
                        args.build_bench,
                    )
                )
            rust = args.rust.resolve() if args.rust else build_rust(build)
            with (
                (
                    args.replay.open("rb") if args.replay else tempfile.TemporaryFile(dir=temporary)
                ) as swift_out,
                tempfile.TemporaryFile(dir=temporary) as rust_out,
            ):
                if swift is not None:
                    capture(swift, selection, swift_out, "Swift")
                capture(rust, selection, rust_out, "Rust")
                fields, words = compare(swift_out, rust_out, domains)
                if args.save:
                    save_reference(swift_out, args.save)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(error, file=sys.stderr)
        return 1
    print(f"Matched all {fields} fields and {words} 32-bit words")
    if args.replay:
        print(f"Compared against the Swift stream in {args.replay}")
    elif args.save:
        print(f"Saved the Swift reference stream to {args.save}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
