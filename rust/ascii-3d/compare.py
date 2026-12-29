import argparse
import filecmp
from functools import lru_cache
import os
from pathlib import Path
import re
import subprocess

crate = Path(__file__).resolve().parent
repo = crate.parents[1]
sources = repo / "Sources"
portable = sources / "Loom3D/Portable"
tests = repo / "Tests/Loom3DPortableTests"
swift_base = "d39f8946b03dd0a544263b80e981093441acbe01"
jobs = os.environ.get("CARGO_BUILD_JOBS", "4")


def reference(out, bridge=False):
    @lru_cache(maxsize=None)
    def swift_source(path):
        if bridge or path.parent != portable or not path.name.startswith("Ascii"):
            return path.read_text(encoding="utf-8")
        name = path.relative_to(repo).as_posix()
        return subprocess.check_output(["git", "show", f"{swift_base}:{name}"], cwd=repo, encoding="utf-8")

    def section(path, start, end=None):
        text = swift_source(path)
        left = text.index(start)
        return text[left:text.index(end, left) if end else None]

    def ascii_file(name):
        return portable / f"Ascii{name}3D.swift"

    config = ascii_file("Config")
    style = ascii_file("Style")
    matrices = sources / "LoomPortableSIMD/Matrices.swift"
    source = [
        "import Foundation",
        section(sources / "LoomPortableSIMD/LoomPortableSIMD.swift", "@inlinable public func simd_min", "@inlinable public func simd_clamp"),
        (sources / "LoomGeometry/PrefixEnd.swift").read_text(encoding="utf-8"),
        section(portable / "Math3D.swift", "public typealias F3", "public typealias M4"),
        section(portable / "Math3D.swift", "extension Float {"),
        "enum Scene3DModel {", section(portable / "Scene.swift", "    static func rgb(", "    func tagId"), "}",
        section(config, "public typealias SceneGlyph3D", "    public init?("), "}",
        "extension Ascii3DConfig {", section(config, "    var asciiAerialRange", "    static func number"), "}",
        section(config, "struct AsciiGlyphSet"),
        section(style, "public enum AsciiNodeStyle", "    static func parse"), "}",
        section(style, "enum AsciiColor").replace("= cbrt(", "= cubeRoot("),
        section(ascii_file("Buffer"), "struct AsciiNodeSets", "    private(set) var sets"), "}",
        section(matrices, "public struct simd_float4x4:", "    @inlinable public init(columns:").replace(": Equatable, Sendable", ""),
        section(matrices, "    @inlinable public init(diagonal: SIMD4", "    @inlinable public subscript(column:"), "}",
        "typealias M4 = simd_float4x4",
        "enum SceneRaster3D {", section(portable / "SceneRaster3D.swift", "    static let maxLanes =", "\n"), "}",
        "enum RasterLane3D {", section(portable / "RasterLane3D.swift", "    static let bandHeight =", "\n"), "}",
        section(ascii_file("Grid"), "struct AsciiGrid3D", "extension Scene3DModel"),
        "struct Scalar { var asDouble: Double? = nil; var asList: [Scalar]? = nil }",
        "extension Ascii3DConfig {",
        section(config, "    static func number", "struct AsciiGlyphSet").replace("Value?", "Scalar?"),
        "extension Ascii3DConfig { init(numbers r: [String: Scalar]) { self.init()",
        section(config, '        if let c = r["cell"]', '        if let s = r["ramp"]'),
        section(config, "        stars = Self.number", "        if let list = r["),
        section(config, "        hueShift = Self.number", '        if let c = r["fogColor"]'),
        section(config, "        shade = Self.number", '        if let a = r["animate"]'),
        section(config, '        if let l = r["levels"]', "        (outline, outlineColor)"),
        section(config, "        focus = Self.number", "    static func outline"), "}",
        section(ascii_file("Pass"), "struct AsciiMasks3D", "final class AsciiPass3D"),
        section(tests / "SceneStage.swift", "struct AsciiRandom", "extension LoomTestPage"),
    ]
    if bridge:
        source.append(swift_source(sources / "LoomBridge/LoomBridge.swift"))
    for name in (["Input", "Bridge"] if bridge else ["Input", "Cells", "Edges", "Image"]):
        source.append(swift_source(ascii_file(name)))
    suites = []
    for name in ["AsciiCells3DTests", "AsciiFastPathTests", "AsciiReferenceTests"]:
        text = (tests / f"{name}.swift").read_text(encoding="utf-8")
        text = text.replace(".analyze(", ".capture(").replace("asciiEdges(input)", "captureEdges(input)")
        source.append(text.replace("image.compose(", "image.capture("))
        suites += [f'run("{name}.{m}") {{ try {name}().{m}() }}' for m in re.findall(r"    func (test\w+)\(", text)]
    source.append((crate / "reference.swift").read_text(encoding="utf-8"))
    source += suites + ["finish()"]
    swift = out / "main.swift"
    contents = re.sub(r"(?m)^(?:@testable )?import (?:Loom\w+|XCTest)\n", "", "\n".join(source))
    binary = out / ("reference.exe" if os.name == "nt" else "reference")
    flags = []
    if bridge:
        env = dict(os.environ, CARGO_TARGET_DIR=str(out / "target"))
        subprocess.run(["cargo", "build", "--locked", "--release", "-p", "loom-bridge", "-j", jobs], cwd=crate, env=env, check=True)
        flags = ["-D", "ASCII_BRIDGE", "-I", str(crate.parent / "bridge/include"),
                 "-L", str(out / "target/release"), "-lloom_bridge"]
        if os.name == "nt":
            flags += ["-lntdll", "-luserenv", "-lws2_32", "-ldbghelp"]
    if bridge or not binary.exists() or not swift.exists() or swift.stat().st_mtime_ns > binary.stat().st_mtime_ns or swift.read_text(encoding="utf-8") != contents:
        swift.write_text(contents, encoding="utf-8")
        subprocess.run(["swiftc", "-O", "-wmo", "-num-threads", jobs, *flags, str(swift), "-o", str(binary)], check=True)
    return binary


def main():
    parser = argparse.ArgumentParser(description="Compare portable Swift ASCII tables with Rust")
    parser.add_argument("out", type=Path)
    parser.add_argument("--bridge", action="store_true", help="also run the Swift callers through loom-bridge")
    args = parser.parse_args()
    out = args.out.resolve()
    out.mkdir(exist_ok=True, parents=True)
    swift = reference(out)
    env = dict(os.environ, CARGO_TARGET_DIR=str(out / "target"))
    subprocess.run(["cargo", "build", "--locked", "--release", "--example", "compare", "-j", jobs], cwd=crate, env=env, check=True)
    rust = out / "target/release/examples" / ("compare.exe" if os.name == "nt" else "compare")
    corpus = out / "tables.bin"
    if args.bridge:
        work = out / "bridge"
        work.mkdir(exist_ok=True)
        current = reference(work, bridge=True)
        actual = work / "tables.bin"
        actual.write_bytes(b"")
        subprocess.run([current, actual], check=True)
    for mode in [], ["--system-root"]:
        corpus.write_bytes(b"")
        subprocess.run([swift, corpus, *mode], check=True)
        if args.bridge and not mode:
            if not filecmp.cmp(corpus, actual, shallow=False):
                raise RuntimeError("Swift through the bridge differs from the Swift reference")
            print("Swift through the bridge matched the reference byte for byte", flush=True)
        with corpus.open("rb") as stream:
            subprocess.run([rust, *mode], stdin=stream, check=True)


if __name__ == "__main__":
    main()
