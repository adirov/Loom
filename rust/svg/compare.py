import argparse
import io
import os
import random
import re
import statistics
import struct
import subprocess
import sys
import tarfile
from pathlib import Path

crate = Path(__file__).resolve().parent
root = crate.parents[1]
WITH_SWIFT_READER = "8968e302b"

DRIVER = r"""import Foundation
#if COUNTING
@testable import LoomCompiler
#else
import LoomCompiler
#endif
import LoomCore

func hex<S: Sequence>(_ bytes: S) -> String where S.Element == UInt8 {
    var out: [UInt8] = []
    let digits = Array("0123456789abcdef".utf8)
    for byte in bytes { out.append(digits[Int(byte >> 4)]); out.append(digits[Int(byte & 15)]) }
    return String(decoding: out, as: UTF8.self)
}

func unhex(_ text: Substring) -> String {
    var out: [UInt8] = []
    var high: UInt8?
    for c in text.utf8 {
        let value = c <= 57 ? c - 48 : c - 87
        if let first = high { out.append(first << 4 | value); high = nil } else { high = value }
    }
    return String(decoding: out, as: UTF8.self)
}

let profiles: [VectorLimits] = [.app, .untrusted, .skinIcon]
let arguments = Array(CommandLine.arguments.dropFirst())

if arguments.first == "time" {
    let sources = try arguments.dropFirst(2).map { try String(contentsOfFile: $0, encoding: .utf8) }
    var times: [Double] = []
    var bytes = 0
    for _ in 0..<Int(arguments[1])! {
        let start = DispatchTime.now().uptimeNanoseconds
        for source in sources {
            if let result = try? LoomSVG.compile(source, limits: .app) { bytes &+= result.vector.content.verbs.count }
        }
        times.append(Double(DispatchTime.now().uptimeNanoseconds - start) / 1e6)
    }
    times.sort()
    let status = try String(contentsOfFile: "/proc/self/status", encoding: .utf8)
    let peak = status.split(separator: "\n").first { $0.hasPrefix("VmHWM") }!.split(separator: " ")[1]
    print(times[times.count / 2], times.last!, peak, bytes)
} else {
#if COUNTING
    setvbuf(stdout, nil, _IOLBF, 0)
    while let line = readLine() {
        let parts = line.split(separator: " ", omittingEmptySubsequences: false)
        var steps = 0
        do {
            let result = try LoomSVG.compile(unhex(parts[1]), limits: profiles[Int(parts[0])!], steps: &steps)
            print("ok", steps, hex(result.vector.encoded()), result.warnings.map { hex($0.utf8) }.joined(separator: ","))
        } catch let error as SVGError {
            print("error", steps, hex(error.message.utf8))
        }
    }
#endif
}
"""

MANIFEST = """// swift-tools-version:6.0
import PackageDescription
let package = Package(name: "svgref", dependencies: [.package(name: "Loom", path: "%s")], targets: [
    .executableTarget(name: "svgref", dependencies: [.product(name: "LoomCompiler", package: "Loom"), .product(name: "LoomCore", package: "Loom")], path: "Sources", swiftSettings: [.swiftLanguageMode(.v5)])])
"""


def build_swift(out, counting):
    reference = out / "reference"
    archive = subprocess.check_output(["git", "archive", WITH_SWIFT_READER], cwd=root)
    tarfile.open(fileobj=io.BytesIO(archive)).extractall(reference, filter="data")
    package = out / ("counting" if counting else "plain")
    (package / "Sources").mkdir(parents=True, exist_ok=True)
    for path, text in ((package / "Package.swift", MANIFEST % reference), (package / "Sources" / "main.swift", DRIVER)):
        if not path.exists() or path.read_text() != text:
            path.write_text(text)
    command = ["swift", "build", "-c", "release", "-j", "8", "--package-path", str(package), "--product", "svgref"]
    if counting:
        command += ["-Xswiftc", "-enable-testing", "-Xswiftc", "-DCOUNTING"]
    subprocess.run(command, check=True)
    return package / ".build" / "release" / "svgref"


def build_rust(out, checked=False):
    target = out / ("checked" if checked else "target")
    env = dict(os.environ, CARGO_TARGET_DIR=str(target))
    if checked:
        env["CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS"] = "true"
    subprocess.run(["cargo", "build", "--release", "--offline", "-j", "8", "--manifest-path", crate / "Cargo.toml", "--example", "compare"], env=env, check=True)
    return target / "release" / "examples" / "compare"


ESCAPES = {"n": "\n", "t": "\t", "r": "\r", '"': '"', "\\": "\\", "0": "\0", "'": "'"}


def unescape(text):
    def one(match):
        if match[1]:
            return chr(int(match[1], 16))
        return ESCAPES.get(match[2], match[0])
    return re.sub(r"\\(?:u\{([0-9a-fA-F]+)\}|(.))", one, text)


def literals(text):
    pattern = re.compile(r'(#*)"""\n(.*?)"""\1|(#+)"(.*?)"\3|"((?:[^"\\\n]|\\.)*)"', re.S)
    for match in pattern.finditer(text):
        if match[2] is not None:
            indent = match[2][match[2].rfind("\n") + 1:]
            body = "\n".join(line[len(indent):] for line in match[2].split("\n")[:-1])
            yield body if match[1] else unescape(re.sub(r"\\\n", "", body))
        elif match[4] is not None:
            yield match[4]
        else:
            yield unescape(match[5])


def written_pictures():
    files = sorted(root.glob("Tests/LoomTests/SVG*.swift")) + [root / "Tests/LoomTests/RuntimeParserTests.swift", root / "Tests/LoomTests/ColorsSVGShadersTests.swift"]
    files += sorted(p for folder in ("Tests", "Devkit/desktop/Tests") for p in (root / folder).rglob("*.swift") if p not in files)
    found = {}
    for path in files:
        if not path.exists():
            continue
        for text in literals(path.read_text()):
            if "<" not in text:
                continue
            if "<svg" not in text:
                text = f'<svg viewBox="0 0 100 100">{text}</svg>'
            found[text] = None
    for path in sorted(root.rglob("*.svg")):
        if ".build" not in path.parts:
            found[path.read_text()] = None
    return list(found)


def heavy_paths(count=6000):
    rng = random.Random(1)
    paths = []
    for i in range(count):
        x, y = rng.uniform(0, 1000), rng.uniform(0, 1000)
        d = f"M{x:.2f} {y:.2f}" + "".join(f"c{rng.uniform(-9, 9):.2f},{rng.uniform(-9, 9):.2f} {rng.uniform(-9, 9):.2f},{rng.uniform(-9, 9):.2f} {rng.uniform(-9, 9):.2f},{rng.uniform(-9, 9):.2f}" for _ in range(12))
        paths.append(f'<path d="{d}a5 5 0 0 1 4 4z" fill="#{rng.getrandbits(24):06x}" stroke="black" stroke-width="0.5" transform="translate({i % 7} {i % 5})"/>')
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1000">{"".join(paths)}</svg>'


def heavy_styles(rules=300, shapes=5000):
    sheet = "".join(f".c{i} {{ fill: #{i * 7919 % 0xffffff:06x}; stroke: navy }} g > rect.c{i}[data-k] {{ stroke-width: {i % 5 + 1}px !important }}" for i in range(rules))
    body = "".join(f'<g class="layer"><rect id="r{i}" class="c{i % rules} d" data-k="1" x="{i % 90}" y="{i % 70}" width="8" height="6" style="opacity:0.9;fill-opacity:.5"/></g>' for i in range(shapes))
    return f'<svg viewBox="0 0 100 100"><style>{sheet}</style>{body}</svg>'


def heavy_effects(count=300):
    parts = ['<defs><linearGradient id="g"><stop offset="0" stop-color="red"/><stop offset="1" stop-color="blue"/></linearGradient>',
             '<pattern id="p" width="4" height="4" patternUnits="userSpaceOnUse"><circle cx="2" cy="2" r="1.5" fill="url(#g)"/></pattern>',
             '<mask id="m" maskUnits="userSpaceOnUse" x="0" y="0" width="1000" height="1000"><rect width="900" height="900" fill="white"/></mask>',
             '<filter id="f"><feGaussianBlur in="SourceAlpha" stdDeviation="2"/><feOffset dx="2" dy="3" result="o"/><feMerge><feMergeNode in="o"/><feMergeNode in="SourceGraphic"/></feMerge></filter>',
             '<clipPath id="c"><circle cx="500" cy="500" r="480"/></clipPath>',
             '<marker id="a" markerWidth="4" markerHeight="4" refX="2" refY="2" orient="auto"><path d="M0 0L4 2L0 4z"/></marker></defs>']
    for i in range(count):
        x, y = i % 20 * 48, i // 20 % 20 * 48
        parts.append(f'<g mask="url(#m)" clip-path="url(#c)"><rect x="{x}" y="{y}" width="40" height="40" rx="6" fill="url(#p)" filter="url(#f)"/>'
                     f'<path d="M{x} {y}l20 10l10 20" fill="none" stroke="url(#g)" marker-start="url(#a)" marker-mid="url(#a)" marker-end="url(#a)" stroke-dasharray="4 2"/></g>')
    return f'<svg viewBox="0 0 1000 1000">{"".join(parts)}</svg>'


NAMES = ["svg", "g", "a", "switch", "use", "path", "rect", "circle", "ellipse", "line", "polyline", "polygon", "defs", "symbol", "linearGradient", "radialGradient", "stop",
         "clipPath", "mask", "pattern", "marker", "filter", "style", "title", "text", "image", "script", "animate", "foreignObject", "s:rect", "x:g", "unknown"]
FILTER_STEPS = ["feFlood", "feOffset", "feGaussianBlur", "feColorMatrix", "feComposite", "feBlend", "feMerge", "feDropShadow", "feTurbulence"]
NUMBERS = ["0", "1", "2", "3", "5", "10", "20", "50", "99.5", "100", "-1", "-5", "-0", "0.0001", "1e-7", "1e3", "1e7", "1e400", "-1e400", "nan", "inf", "", " ", ".5", "5.", "+3", "0x1A", "1,5", "12345678901234567890123", "1e-400", "3.4028235e38"]
UNITS = ["", "", "", "%", "px", "pt", "pc", "mm", "cm", "in", "em", "ex", "rem", "q", "PX", "Q", "deg", "rad", "turn", "grad", "zz"]
COLORS = ["red", "blue", "none", "#000", "#abcd", "#123456", "#12345678", "#12", "#ggg", "currentColor", "transparent", "context-fill", "context-stroke", "inherit", "var(--a)", "Gray",
          "rgb(1,2,3)", "rgb(10%,20%,30%)", "rgba(1,2,3,.5)", "rgb(1 2 3 / 50%)", "rgb(1,2%,3)", "rgb(none 2 3)", "hsl(120,50%,40%)", "hsl(1turn 50% 40%)", "hsl(-90deg 200% 40%/0.3)", "hsl(1e308,50%,50%)", "rgb(1,,2,3)", "nope",
          "url(#a)", "url(#b) red", "url(#c)none", "url( '#d' )", "url(x.svg#e)", "url(#a) currentColor", "url(#zz", "url(#p)", "url(#a) junk"]
IDS = ["a", "b", "c", "d", "e", "f", "g", "p", "m", "k", "clip", "\u00fc", "a b"]
ODD = ["\u00e9", "e\u0301", "\u0301", "\r\n", "\u00a0", "\u200b", "\U0001F468\u200d\U0001F469", "\U0001F1EB\U0001F1F7", "\uac00", "\u0915\u094d\u0915", "K", "\u0130", "\u03a3\u03a3", "\f", "&amp;", "&#65;", "&#x41;", "&lt;", "&nope;", "&", "&#-0;", "&#+66;", "&#xD800;", "<", ">", "\"", "'", ";", ":", "!", "(", ")", "{", "}", "[", "]", "/*", "*/", "<!--", "-->", "\0"]


def number(rng):
    if rng.random() < 0.7:
        return str(rng.choice([rng.randint(-20, 120), round(rng.uniform(-10, 100), rng.randint(0, 4))]))
    return rng.choice(NUMBERS)


def length(rng):
    return number(rng) + (rng.choice(UNITS) if rng.random() < 0.3 else "")


def many(rng, count, separator=" "):
    return separator.join(number(rng) for _ in range(count))


def path_data(rng):
    out = []
    for _ in range(rng.randint(0, 8)):
        c = rng.choice("MmLlHhVvCcSsQqTtAaZzx") if out else rng.choice("MmMmLz ")
        count = {"m": 2, "l": 2, "h": 1, "v": 1, "c": 6, "s": 4, "q": 4, "t": 2, "a": 7, "z": 0}.get(c.lower(), 1)
        if rng.random() < 0.1:
            count += rng.choice([-1, 1, 2])
        values = [number(rng) for _ in range(max(0, count))]
        if c.lower() == "a" and len(values) == 7 and rng.random() < 0.9:
            values[3], values[4] = rng.choice("01"), rng.choice("01")
        out.append(c + rng.choice([" ", ",", ""]).join(values) + rng.choice(["", " ", ",", "\n"]))
    return "".join(out)


def transform(rng):
    out = []
    for _ in range(rng.randint(1, 3)):
        name = rng.choice(["matrix", "translate", "scale", "translateX", "translateY", "scaleX", "scaleY", "rotate", "skewX", "skewY", "bad"])
        count = {"matrix": 6, "translate": 2, "scale": 2, "rotate": rng.choice([1, 3])}.get(name, 1)
        if rng.random() < 0.15:
            count = rng.randint(0, 7)
        values = [number(rng) + (rng.choice(UNITS) if rng.random() < 0.1 else "") for _ in range(count)]
        out.append(f"{name}({rng.choice([' ', ','] ).join(values)})")
    return rng.choice([" ", ",", ""]).join(out) + rng.choice(["", "", ",", " x"])


def filter_value(rng):
    one = rng.choice([f"url(#{rng.choice(IDS)})", f"blur({length(rng)})", f"drop-shadow({length(rng)} {length(rng)} {rng.choice(['', number(rng)])} {rng.choice(COLORS)})",
                      "blur()", "none", "sepia(1)", "drop-shadow(1px 2px rgb(1, 2, 3))", "url(#f) blur(2px)", "blur(2", "blur(5%)"])
    return one + (" " + one if rng.random() < 0.1 else "")


def value(rng, name):
    if name in ("fill", "stroke", "color", "stop-color", "flood-color", "background", "background-color"):
        return rng.choice(COLORS)
    if name == "d":
        return path_data(rng)
    if name in ("transform", "gradientTransform", "patternTransform"):
        return transform(rng)
    if name == "points":
        return many(rng, rng.randint(0, 9), rng.choice([" ", ","]))
    if name == "viewBox":
        return rng.choice(["0 0 100 100", "0 0 10 20", many(rng, 4), many(rng, rng.randint(0, 6))])
    if name == "preserveAspectRatio":
        return rng.choice(["none", "xMidYMid meet", "xMinYMax slice", "defer xMaxYMin", "xMidYMid", "xmidymid", "slice", "", "xMidYMi\u00e9"])
    if name in ("href", "xlink:href", "l:href"):
        return "#" + rng.choice(IDS) if rng.random() < 0.9 else rng.choice(["x.svg", "", "#"])
    if name == "id":
        return rng.choice(IDS)
    if name == "class":
        return " ".join(rng.choice(["x", "y", "z", "\u00fc"]) for _ in range(rng.randint(0, 3)))
    if name in ("clip-path", "mask", "marker", "marker-start", "marker-mid", "marker-end"):
        return rng.choice([f"url(#{rng.choice(IDS)})", "none", "inherit", f"url('#{rng.choice(IDS)}')", "url(#a) x", "inset(1px)", "border-box", "url(a)"])
    if name == "filter":
        return filter_value(rng)
    if name in ("opacity", "fill-opacity", "stroke-opacity", "stop-opacity", "flood-opacity", "offset"):
        return rng.choice([number(rng), str(round(rng.random(), 6)), "0.5", "50%", "0", "0.00005"])
    if name in ("fill-rule", "clip-rule"):
        return rng.choice(["nonzero", "evenodd", "initial", " EvenOdd ", "x"])
    if name == "stroke-dasharray":
        return rng.choice([many(rng, rng.randint(0, 5), rng.choice([" ", ",", ", "])), "none", "1,,2", "1,\r\n2", "0 0", "4 2,", many(rng, 40), "inherit"])
    if name == "paint-order":
        return " ".join(rng.sample(["fill", "stroke", "markers", "normal", "x", "fill"], rng.randint(0, 3)))
    if name == "display":
        return rng.choice(["none", "inline", " None ", "block"])
    if name == "visibility":
        return rng.choice(["visible", "hidden", "collapse", "initial", "inherit"])
    if name == "overflow":
        return rng.choice(["visible", "hidden", "auto", "inherit", "scroll"])
    if name == "transform-origin":
        return rng.choice(["center", "left top", "top right", f"{length(rng)} {length(rng)}", "bottom", "a b c d", "50% 50% 0"])
    if name == "transform-box":
        return rng.choice(["view-box", "fill-box", "content-box"])
    if name in ("gradientUnits", "patternUnits", "patternContentUnits", "maskUnits", "maskContentUnits", "clipPathUnits", "filterUnits", "primitiveUnits", "markerUnits"):
        return rng.choice(["userSpaceOnUse", "objectBoundingBox", "strokeWidth"])
    if name == "spreadMethod":
        return rng.choice(["pad", "reflect", "repeat"])
    if name == "orient":
        return rng.choice(["auto", "auto-start-reverse", length(rng), "90", "1turn", " 45deg "])
    if name in ("refX", "refY"):
        return rng.choice([length(rng), "left", "center", "right", "top", "bottom"])
    if name == "stroke-linecap":
        return rng.choice(["butt", "round", "square", "x"])
    if name == "stroke-linejoin":
        return rng.choice(["miter", "round", "bevel", "arcs", "x"])
    if name == "font-size":
        return rng.choice([length(rng), "inherit", "200%", "2em", "3rem"])
    if name == "mix-blend-mode":
        return rng.choice(["normal", "multiply"])
    if name == "color-interpolation" or name == "color-interpolation-filters":
        return rng.choice(["sRGB", "linearRGB", "auto", "inherit"])
    if name == "mask-mode":
        return rng.choice(["alpha", "luminance", "match-source", "alpha,luminance", "x"])
    if name == "mask-type":
        return rng.choice(["alpha", "luminance"])
    if name == "systemLanguage":
        return rng.choice(["en", "fr", "fr, en-US", "", "-en", "EN"])
    if name == "stdDeviation":
        return rng.choice([number(rng), many(rng, 2), "2", "2 2", "0"])
    if name in ("in", "in2", "result"):
        return rng.choice(["SourceGraphic", "SourceAlpha", "BackgroundImage", "r", "s"])
    if name == "operator":
        return rng.choice(["over", "in", "out", "arithmetic", "xor", "atop"])
    if name == "mode":
        return rng.choice(["normal", "multiply"])
    if name == "type":
        return rng.choice(["matrix", "saturate", "text/css", "text/x"])
    if name == "values":
        rows = [rng.choice(["0 0 0 0", "1 0 0 0"]) + " " + rng.choice(["0", "1", "0.5"]) for _ in range(3)]
        return " ".join(rows) + " 0 0 0 " + rng.choice(["1", "0.5", "127", "0", "-1"]) + " 0"
    if name in ("k1", "k2", "k3", "k4"):
        return rng.choice({"k1": ["0"], "k2": ["-1", "0"], "k3": ["1"], "k4": ["0"]}[name])
    if name == "media":
        return rng.choice(["all", "screen", "print", "(max-width: 1px)", "print,,screen", ""])
    if name == "xmlns":
        return rng.choice(["http://www.w3.org/2000/svg", "http://www.w3.org/1999/xhtml", "urn:x"])
    if name in ("xmlns:s", "xmlns:x", "xmlns:l", "xmlns:xlink"):
        return rng.choice(["http://www.w3.org/2000/svg", "http://www.w3.org/1999/xlink", "urn:x"])
    return length(rng)


COMMON = ["fill", "stroke", "stroke-width", "transform", "opacity", "id", "class", "style", "display", "visibility", "clip-path", "mask", "filter", "color", "fill-opacity", "stroke-opacity",
          "fill-rule", "clip-rule", "stroke-linecap", "stroke-linejoin", "stroke-miterlimit", "stroke-dasharray", "stroke-dashoffset", "paint-order", "font-size", "marker", "marker-start", "marker-mid", "marker-end",
          "transform-origin", "transform-box", "overflow", "systemLanguage", "mix-blend-mode", "background-color", "color-interpolation", "mask-mode", "mask-type", "onload", "requiredExtensions"]
SPECIFIC = {"svg": ["viewBox", "width", "height", "preserveAspectRatio", "x", "y", "xmlns", "xmlns:s", "xmlns:x", "xmlns:l", "xmlns:xlink"], "path": ["d", "d", "d", "pathLength"], "rect": ["x", "y", "width", "height", "rx", "ry", "pathLength"],
            "circle": ["cx", "cy", "r"], "ellipse": ["cx", "cy", "rx", "ry"], "line": ["x1", "y1", "x2", "y2"], "polyline": ["points"], "polygon": ["points"], "use": ["href", "xlink:href", "l:href", "x", "y", "width", "height"],
            "symbol": ["viewBox", "width", "height", "preserveAspectRatio", "x", "y"], "linearGradient": ["x1", "y1", "x2", "y2", "gradientUnits", "gradientTransform", "spreadMethod", "href"],
            "radialGradient": ["cx", "cy", "r", "fx", "fy", "fr", "gradientUnits", "gradientTransform", "spreadMethod", "xlink:href"], "stop": ["offset", "stop-color", "stop-opacity"], "clipPath": ["clipPathUnits"],
            "mask": ["x", "y", "width", "height", "maskUnits", "maskContentUnits"], "pattern": ["x", "y", "width", "height", "viewBox", "patternUnits", "patternContentUnits", "patternTransform", "preserveAspectRatio", "href"],
            "marker": ["viewBox", "markerWidth", "markerHeight", "refX", "refY", "orient", "markerUnits", "preserveAspectRatio"], "filter": ["x", "y", "width", "height", "filterUnits", "primitiveUnits", "href"],
            "style": ["type", "media"]}
STEP_ATTRIBUTES = ["in", "in2", "result", "dx", "dy", "stdDeviation", "flood-color", "flood-opacity", "values", "type", "operator", "mode", "k1", "k2", "k3", "k4", "color-interpolation-filters", "color", "style"]


def selector(rng):
    def compound():
        out = rng.choice(["", "rect", "g", "path", "*", "stop", "svg"])
        for _ in range(rng.randint(0 if out else 1, 2)):
            out += rng.choice([".x", ".y", "#a", "#b", ":root", "[fill]", "[fill=red]", "[d]", "[data-k=\"1\"]", "[id='a']", ".\u00fc", "[x = 1]"])
        return out
    text = compound()
    for _ in range(rng.choice([0, 0, 1, 2])):
        text += rng.choice([" ", ">", " > "]) + compound()
    if rng.random() < 0.08:
        text += rng.choice([":hover", " >", " ~ a", "::before", " 1a", ">>g", "[x", "[x=a b]"])
    return text


def declarations(rng):
    out = []
    for _ in range(rng.randint(0, 4)):
        name = rng.choice(COMMON + ["stop-color", "stop-opacity", "d", "id", "Fill", "transform"])
        out.append(f"{name}{rng.choice([':', ' : '])}{value(rng, name.lower())}{rng.choice(['', '', '', ' !important', '!IMPORTANT', ' ! important', ' !x'])}")
    return rng.choice([";", "; "]).join(out) + rng.choice(["", ";", ";;", " /* c */", "/*", "'"])


def sheet(rng):
    rules = [f"{', '.join(selector(rng) for _ in range(rng.choice([1, 1, 2])))} {{ {declarations(rng)} }}" for _ in range(rng.randint(1, 6))]
    if rng.random() < 0.2:
        rules.append(rng.choice(["@media screen { rect { fill: red } }", "@media (x) { g { fill: red } }", "@import url(a);", "@font-face { x: y }", "@keyframes a { from { x: 1 } }", "@supports x { a { } }", "<!--", "-->", "/* a */", "}{", "a{fill:url('}')}"]))
    rng.shuffle(rules)
    text = " ".join(rules)
    return f"<![CDATA[{text}]]>" if rng.random() < 0.1 else text


def element(rng, depth, name=None, in_filter=False):
    if in_filter:
        name = name or rng.choice(FILTER_STEPS)
        attributes = rng.sample(STEP_ATTRIBUTES, rng.randint(0, 6))
    else:
        name = name or rng.choice(NAMES)
        specific = SPECIFIC.get(name, [])
        attributes = rng.sample(specific, rng.randint(len(specific) // 3, len(specific))) if specific else []
        attributes += rng.sample(COMMON, rng.randint(0, 4))
        if rng.random() < 0.25:
            attributes.append("id")
    seen = dict.fromkeys(attributes)
    text = name
    for key in seen:
        if key == "style" and name != "style":
            content = declarations(rng)
        else:
            content = value(rng, key)
        if rng.random() < 0.02:
            content = rng.choice(ODD) + content + rng.choice(ODD)
        quote = '"' if '"' not in content else "'"
        text += f" {key}={quote}{content}{quote}"
    children = ""
    if name == "style":
        children = sheet(rng)
    elif name == "feMerge":
        children = "".join(f'<feMergeNode in="{value(rng, "in")}"/>' for _ in range(rng.randint(0, 10)))
    elif name == "filter":
        children = "".join(element(rng, depth + 1, in_filter=True) for _ in range(rng.randint(0, 4)))
    elif name in ("linearGradient", "radialGradient"):
        children = "".join(element(rng, depth + 1, "stop") for _ in range(rng.choice([0, 1, 2, 3, 4, 20])))
    elif depth < 4 and name in ("svg", "g", "a", "switch", "defs", "symbol", "clipPath", "mask", "pattern", "marker", "unknown", "x:g"):
        children = "".join(element(rng, depth + 1) for _ in range(rng.randint(0, 4 if depth else 8)))
    elif rng.random() < 0.03:
        children = rng.choice(ODD)
    return f"<{text}>{children}</{name}>" if children or rng.random() < 0.2 else f"<{text}/>"


def document(rng):
    defs = []
    for identity in rng.sample(["a", "b", "c", "d", "e", "f", "m", "k", "p"], rng.randint(0, 6)):
        kind = {"a": "linearGradient", "b": "radialGradient", "c": "clipPath", "d": "symbol", "e": "g", "f": "filter", "m": "mask", "k": "marker", "p": "pattern"}[identity]
        if rng.random() < 0.15:
            kind = rng.choice(["mask", "clipPath", "pattern", "marker", "g", "filter"])
        built = element(rng, 1, kind)
        defs.append(re.sub(r"^<(\S+?)(?=[ />])", lambda m: f'<{m[1]} id="{identity}"', re.sub(r' id="[^"]*"', "", built, count=1)))
    style = f"<style>{sheet(rng)}</style>" if rng.random() < 0.35 else ""
    references = []
    for _ in range(rng.randint(1, 6)):
        shape = element(rng, 1, rng.choice(["rect", "path", "circle", "g", "use", "svg", "line", "polygon", "switch"]))
        if rng.random() < 0.6:
            extra = rng.choice([("fill", "url(#a)"), ("fill", "url(#b)"), ("fill", "url(#p)"), ("mask", "url(#m)"), ("clip-path", "url(#c)"), ("filter", "url(#f)"), ("marker", "url(#k)"), ("stroke", "url(#a)"), ("href", "#d"), ("href", "#e")])
            if f" {extra[0]}=" not in shape.split(">")[0]:
                shape = re.sub(r"^<(\S+?)(?=[ />])", lambda m: f'<{m[1]} {extra[0]}="{extra[1]}"', shape)
        references.append(shape)
    body = style + "".join(defs) + "".join(references)
    head = rng.choice(['viewBox="0 0 100 100"', 'viewBox="0 0 100 100" width="50" height="60"', 'width="24" height="24"', "", f'viewBox="{many(rng, 4)}"', 'viewBox="0 0 10 10" transform="rotate(10)"'])
    text = f'<svg xmlns="http://www.w3.org/2000/svg" {head}>{body}</svg>'
    if rng.random() < 0.1:
        entity = rng.choice(['<!ENTITY r "<rect width=\'5\' height=\'5\'/>">', '<!ENTITY r "red">', '<!ENTITY r "&r;&r;">', '<!ENTITY r "<g>">', '<!ENTITY r "&s;"><!ENTITY s "M0 0L5 5">', "<!-- <!ENTITY r 'x'> --><!ENTITY r ' 5 '>"])
        place = rng.choice([("</svg>", "&r;</svg>"), ('fill="red"', 'fill="&r;"'), ('width="', 'width="&r;'), ('d="', 'd="&r;'), ("<style>", "<style>&r;")])
        text = f"<?xml version='1.0'?><!DOCTYPE svg [{entity}]>" + text.replace(place[0], place[1], 2)
    return text


def mutate(rng, text):
    for _ in range(rng.choice([1, 1, 1, 2, 4])):
        kind = rng.randrange(8)
        at = rng.randrange(len(text) + 1)
        if kind == 0:
            text = text[:at]
        elif kind == 1:
            text = text[:at] + text[at + rng.randint(1, 8):]
        elif kind == 2:
            text = text[:at] + rng.choice(ODD) + text[at:]
        elif kind == 3:
            found = list(re.finditer(r"-?\d+(?:\.\d+)?", text))
            if found:
                m = rng.choice(found)
                text = text[:m.start()] + rng.choice(NUMBERS) + text[m.end():]
        elif kind == 4:
            found = list(re.finditer(r'[\w:-]+="[^"]*"', text))
            if len(found) > 1:
                a, b = rng.sample(found, 2)
                a, b = sorted([a, b], key=lambda m: m.start())
                text = text[:a.start()] + b[0] + text[a.end():b.start()] + a[0] + text[b.end():]
        elif kind == 5:
            end = min(len(text), at + rng.randint(1, 60))
            text = text[:end] + text[at:end] * rng.choice([1, 2, 5]) + text[end:]
        elif kind == 6:
            found = list(re.finditer(r'="([^"]*)"', text))
            keys = list(re.finditer(r'([\w:-]+)="', text))
            if found and keys:
                m = rng.choice(found)
                text = text[:m.start(1)] + value(rng, rng.choice(keys)[1]) + text[m.end(1):]
        else:
            text = text[:at] + element(rng, 3) + text[at:]
    return text


def limits_cases(rng):
    out = []
    for n in (10, 11, 12, 13, 25, 26, 39, 40, 41, 63, 64, 65, 70):
        out.append('<svg viewBox="0 0 9 9">' + "<g opacity='.5'>" * n + '<rect width="1" height="1"/>' + "</g>" * n + "</svg>")
    for n in (3, 4, 5, 7, 8, 9, 10):
        chain = "".join(f'<g id="u{i}"><use href="#u{i + 1}"/><use href="#u{i + 1}" x="1"/></g>' for i in range(n))
        out.append(f'<svg viewBox="0 0 9 9"><defs>{chain}<rect id="u{n}" width="1" height="1"/></defs><use href="#u0"/></svg>')
    for n in (255, 256, 257, 1999, 2000, 2001, 9000):
        out.append('<svg viewBox="0 0 9 9">' + '<rect width="1" height="1"/>' * n + "</svg>")
        out.append('<svg viewBox="0 0 9 9"><path d="M0 0' + "l1 1" * (n * 20) + '"/></svg>')
    for n in (15, 16, 17, 31, 32, 33, 129, 257):
        stops = "".join(f'<stop offset="{i / n}" stop-color="#{i % 9}{i % 7}f"/>' for i in range(n))
        out.append(f'<svg viewBox="0 0 9 9"><linearGradient id="a" color-interpolation="linearRGB">{stops}</linearGradient><rect width="1" height="1" fill="url(#a)"/></svg>')
        clips = "".join(f'<clipPath id="c{i}"><rect width="1" height="1"/></clipPath><rect width="1" height="1" clip-path="url(#c{i})"/>' for i in range(n))
        out.append(f'<svg viewBox="0 0 9 9">{clips}</svg>')
        out.append('<svg viewBox="0 0 9 9"><rect ' + " ".join(f'a{i}="1"' for i in range(n)) + ' width="1" height="1"/></svg>')
    bomb = '<!ENTITY a "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx">' + "".join(f'<!ENTITY {chr(98 + i)} "{("&" + chr(97 + i) + ";") * 10}">' for i in range(5))
    out.append(f'<!DOCTYPE svg [{bomb}]><svg viewBox="0 0 9 9">&f;</svg>')
    out.append(f'<!DOCTYPE svg [{bomb}]><svg viewBox="0 0 9 9"><rect fill="&f;" width="1" height="1"/></svg>')
    rules = "".join(f"g g g g g rect.k{i} {{ fill: red }} " for i in range(2000))
    out.append(f'<svg viewBox="0 0 9 9"><style>{rules}</style>' + "<g>" * 9 + '<rect class="k1" width="1" height="1"/>' * 200 + "</g>" * 9 + "</svg>")
    out.append('<svg viewBox="0 0 9 9"><style>rect { fill: red !important; stroke: ' + "u" * 4000 + " }</style>" + '<rect width="1" height="1"/>' * 3000 + "</svg>")
    for n in (1, 2, 3, 4, 5, 7, 8, 9, 13, 400):
        for place in (0, 1):
            link = [f'clip-path="url(#n{i + 1})"' if i + 1 < n else "" for i in range(n)]
            chain = "".join(f'<clipPath id="n{i}" {(k, "")[place]}><rect width="9" height="9" transform="scale(.{i % 9 + 1})" {("", k)[place]}/></clipPath>' for i, k in enumerate(link))
            out.append(f'<svg viewBox="0 0 9 9">{chain}<rect width="1" height="1" clip-path="url(#n0)"/></svg>')
        twice = "".join('<clipPath id="t%d" %s><rect width="9" height="9" %s/></clipPath><g clip-path="url(#t%d)"><rect width="1" height="1"/></g>' % (i, k, k, i) for i in range(n) for k in [f'clip-path="url(#t{i - 1})"' if i else ""])
        out.append(f'<svg viewBox="0 0 9 9">{twice}</svg>')
    for text in list(out):
        out.append(text.replace('<svg viewBox="0 0 9 9">', '<svg viewBox="0 0 9 9"><pattern id="p" width="1" height="1" patternUnits="userSpaceOnUse"><rect width="1" height="1"/></pattern><rect width="8" height="8" fill="url(#p)"/>'))
    return out


FAR = ["1e7", "-1e7", "9999999", ".5e8", "1e16", "-4e22", "1e38", "-1e38"]


def far_cases(rng, count=3000):
    def far(plain):
        return rng.choice(FAR) if rng.random() < 0.3 else str(plain)

    def box():
        return f"{far(0)} {far(0)} {far(rng.choice([1, 24, 300]))} {far(rng.choice([2, 24, 150]))}"

    def shape():
        extra = rng.choice(["", ' filter="url(#f)"', ' filter="blur(2)"', ' mask="url(#m)"', ' clip-path="url(#c)"', ' fill="url(#g)"', f' transform="scale({far(3)})"',
                            f' transform="translate({far(1)} {far(2)}) rotate({far(30)})"', f' stroke="red" stroke-width="{far(2)}"', f' stroke="red" stroke-dasharray="{far(4)} {far(2)}" pathLength="{far(10)}"'])
        return rng.choice([f'<line x2="{far(9)}" stroke="red"{extra}/>', f'<rect x="{far(1)}" y="{far(1)}" width="{far(5)}" height="{far(5)}" rx="{far(1)}"{extra}/>',
                           f'<circle cx="{far(5)}" r="{far(3)}"{extra}/>', f'<polygon points="{far(76)},4 73,{far(9)}"{extra}/>', f'<path d="M{far(0)} 0l{far(4)} {far(4)}h{far(2)}"{extra}/>'])

    out = []
    for _ in range(count):
        units = rng.choice(["objectBoundingBox", "userSpaceOnUse"])
        defs = (f'<filter id="f" filterUnits="{units}" x="{far(0)}" width="{far(2)}"><feGaussianBlur stdDeviation="{far(1)}"/></filter>'
                f'<mask id="m" maskUnits="{units}" x="{far(0)}" width="{far(2)}"><rect width="{far(9)}" height="9" fill="white"/></mask>'
                f'<clipPath id="c"><rect x="{far(0)}" width="{far(9)}" height="9"/></clipPath>'
                f'<linearGradient id="g" gradientUnits="{units}" x1="{far(0)}" x2="{far(1)}"><stop stop-color="red"/><stop offset="1"/></linearGradient>')
        inner = "".join(shape() for _ in range(rng.choice([1, 1, 2])))
        for _ in range(rng.choice([0, 1, 1, 2])):
            view = f' viewBox="{box()}"' if rng.random() < 0.7 else ""
            size = f' width="{far(20)}" height="{far(10)}"' if rng.random() < 0.3 else ""
            inner = f'<svg x="{far(2)}" y="{far(3)}"{view}{size}>{inner}</svg>'
        head = f' viewBox="{box()}"' if rng.random() < 0.3 else ""
        out.append((rng.choice([0, 0, 1, 2]), f"<svg{head}>{defs}{inner}</svg>"))
    return out


def corpus(count, seed):
    rng = random.Random(seed)
    written = written_pictures()
    cases = [(mode, text) for text in written + limits_cases(rng) for mode in range(3)]
    for text in written:
        if len(text) < 600:
            cases.extend((0, text[:end]) for end in range(rng.randrange(1, 9), len(text), 8))
    seeds = [t for t in written if len(t) < 3000]
    fixed = len(cases)
    while len(cases) < fixed + count:
        pick = rng.random()
        text = document(rng) if pick < 0.65 else mutate(rng, rng.choice(seeds) if pick < 0.85 else document(rng))
        cases.append((rng.choice([0, 0, 0, 0, 1, 2]), text))
    return cases + far_cases(random.Random(seed))


def run(program, lines, env):
    done = []
    at = 0
    while at < len(lines):
        result = subprocess.run([program], input="".join(lines[at:]), capture_output=True, text=True, env=env)
        *output, tail = result.stdout.split("\n")
        remaining = len(lines) - at
        if len(output) > remaining:
            raise RuntimeError(f"{program}: {len(output)} replies for {remaining} inputs")
        if result.returncode == 0:
            if tail or len(output) != remaining:
                raise RuntimeError(
                    f"{program}: {len(output)} complete replies for {remaining} inputs"
                )
        elif len(output) == remaining:
            result.check_returncode()
        done.extend(output)
        at += len(output)
        if at < len(lines):
            message = " ".join(result.stderr.split())[:300]
            done.append(f"crash {result.returncode} {message}")
            at += 1
    return done


def decoded(line):
    fields = line.split(" ")
    if fields[0] == "crash":
        return line
    if fields[0] == "error":
        return f"error steps={fields[1]} {bytes.fromhex(fields[2]).decode(errors='replace')!r}"
    warnings = [bytes.fromhex(w).decode(errors="replace") for w in fields[3].split(",") if w]
    return f"ok steps={fields[1]} bytes={len(fields[2]) // 2}:{fields[2][:400]} {warnings}"


def close(a, b):
    a, b = a.split(" "), b.split(" ")
    if a[0] != "ok" or b[0] != "ok" or a[1::2] != b[1::2] or len(a[2]) != len(b[2]):
        return False
    a, b = bytes.fromhex(a[2]), bytes.fromhex(b[2])
    at = 0
    while at < len(a):
        if a[at] == b[at]:
            at += 1
            continue
        for start in range(max(at - 3, 0), min(at, len(a) - 4) + 1):
            x, y = struct.unpack_from("<f", a, start)[0], struct.unpack_from("<f", b, start)[0]
            if abs(x - y) <= 1e-6 * max(1, abs(x), abs(y)):
                at = start + 4
                break
        else:
            return False
    return True


def rounded_by_the_mac(text, a, b):
    if sys.platform != "darwin":
        return False
    return close(a, b) or "\0" in text or re.search(r"&#(-?0+|x-?0+);", text) is not None


def compare(out, count, seed):
    swift = build_swift(out, True)
    rust = build_rust(out, True)
    env = dict(os.environ, SWIFT_DETERMINISTIC_HASHING="1")
    cases = corpus(count, seed)
    different = []
    accepted = refused = crashed = drawn = rounded = 0
    kinds = {}
    for start in range(0, len(cases), 2000):
        batch = cases[start:start + 2000]
        lines = [f"{mode} {text.encode('utf-8', 'replace').hex()}\n" for mode, text in batch]
        old = run(swift, lines, env)
        new = run(rust, lines, env)
        for (mode, text), a, b in zip(batch, old, new):
            fields = a.split(" ")
            accepted += fields[0] == "ok"
            refused += fields[0] == "error"
            crashed += fields[0] == "crash"
            if fields[0] == "ok":
                drawn += len(fields[2]) > 80
                for warning in fields[3].split(","):
                    name = re.sub(r"\d+", "N", bytes.fromhex(warning).decode(errors="replace"))[:30]
                    kinds[name] = kinds.get(name, 0) + 1
            elif fields[0] == "error":
                name = "error " + re.sub(r"\d+", "N", bytes.fromhex(fields[2]).decode(errors="replace"))[:30]
                kinds[name] = kinds.get(name, 0) + 1
            if a != b and rounded_by_the_mac(text, a, b):
                rounded += 1
            elif a != b:
                different.append((mode, text, decoded(a), decoded(b)))
        if len(different) > 200:
            break
    unstable = []
    hashed = {k: v for k, v in env.items() if k != "SWIFT_DETERMINISTIC_HASHING"}
    for case in list(different):
        mode, text, _, b = case
        line = f"{mode} {text.encode('utf-8', 'replace').hex()}\n"
        answers = {decoded(run(swift, [line], hashed)[0]) for _ in range(40)}
        if len(answers) > 1 and b in answers:
            different.remove(case)
            unstable.append(case)
    (out / "unstable.txt").write_text("".join(f"mode {m}\n{t!r}\n\n" for m, t, _, _ in unstable), errors="replace")
    written = out / "differences.txt"
    written.write_text("".join(f"mode {m}\n{t!r}\nswift {a}\nrust  {b}\n\n" for m, t, a, b in sorted(different, key=lambda d: len(d[1]))), errors="replace")
    (out / "kinds.txt").write_text("".join(f"{v} {k}\n" for k, v in sorted(kinds.items(), key=lambda i: -i[1])))
    print(f"seed {seed}: {len(cases)} inputs, {accepted} accepted ({drawn} with drawing), {refused} refused, {crashed} crashed Swift, {len(kinds)} kinds of message, {len(different)} differences, {len(unstable)} more where Swift itself answers differently from run to run, {rounded} more where the Mac rounds a transform differently or reads a number up to a zero character")
    return not different


def bench(out, swift_only):
    programs = [("swift", build_swift(out, False))]
    if not swift_only:
        programs.append(("rust", build_rust(out)))
    folder = out / "pictures"
    folder.mkdir(exist_ok=True)
    pictures = [p for p in written_pictures() if len(p) < 100_000]
    scenes = {"icons": pictures, "paths": [heavy_paths()], "styles": [heavy_styles()], "effects": [heavy_effects()]}
    for name, sources in scenes.items():
        files = []
        for index, source in enumerate(sources):
            path = folder / f"{name}{index}.svg"
            path.write_text(source)
            files.append(str(path))
        row = [f"{name}: {len(files)} pictures, {sum(map(len, sources))} bytes"]
        runs = {label: [] for label, _ in programs}
        for _ in range(5):
            for label, program in programs:
                runs[label].append(subprocess.run([program, "time", "21", *files], check=True, capture_output=True, text=True).stdout.split())
        for label, taken in runs.items():
            row.append(f"{label} typical {statistics.median(float(r[0]) for r in taken):.3f} ms, worst {max(float(r[1]) for r in taken):.3f} ms, peak {statistics.median(int(r[2]) for r in taken)} kB, check {taken[0][3]}")
        print(" | ".join(row), flush=True)


def main():
    parser = argparse.ArgumentParser(description="Compare the Rust and Swift readers of SVG pictures: stored bytes, warnings, steps or the error.")
    parser.add_argument("out", type=Path, help="directory for build products")
    parser.add_argument("--bench", action="store_true", help="measure time and peak memory instead of comparing")
    parser.add_argument("--swift-only", action="store_true")
    parser.add_argument("--count", type=int, default=60_000)
    parser.add_argument("--seed", type=int, default=3970)
    args = parser.parse_args()
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    if args.bench:
        bench(out, args.swift_only)
    else:
        if not compare(out, args.count, args.seed):
            sys.exit(f"differences are in {out / 'differences.txt'}")


if __name__ == "__main__":
    main()
