import argparse
import math
import os
import random
import struct
import subprocess
import sys
from pathlib import Path

if __package__:
    from .command_replies import read_replies
else:
    from command_replies import read_replies

parser = argparse.ArgumentParser(description="Compare the Rust logic of the editor window (design palette, Value.literalPrefix, the model of the element tree, the library browser state and the values of its document) with the Swift files of Sources/LoomTools/Portable on seeded inputs, byte for byte.")
parser.add_argument("out", type=Path, help="directory for the build products and the two answers")
parser.add_argument("--cases", type=int, default=3000, help="random cases of each kind")
parser.add_argument("--seed", type=int, default=4622)
parser.add_argument("--built", action="store_true", help="use the two programs of an earlier run")
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
here = Path(__file__).resolve().parent / "editor_window"
repo = Path(__file__).resolve().parents[3]
portable = repo / "Sources/LoomTools/Portable"
swift_program = out / "swift-editor-window"
rust_program = out / "target/release/examples/editor_window_dump"
rng = random.Random(args.seed)


def hexed(text):
    return text.encode("utf-8", "surrogatepass").hex() if text else "-"


def bits(x):
    return struct.pack(">d", x).hex()


def lines_of(path):
    return path.read_text().split("\n")


def build():
    swiftc = os.environ.get("SWIFTC", "swiftc")
    modules = out / "modules"
    modules.mkdir(exist_ok=True)
    common = [swiftc, "-parse-as-library", "-package-name", "loom", "-suppress-warnings", "-module-cache-path", str(out / "cache")]
    subprocess.run([*common, "-emit-module", "-emit-module-path", modules / "LoomCore.swiftmodule", "-module-name", "LoomCore", "-c", here / "core_stub.swift", "-o", modules / "core.o"], check=True)
    subprocess.run([*common, "-emit-module", "-emit-module-path", modules / "LoomCompiler.swiftmodule", "-module-name", "LoomCompiler", "-I", modules,
                    "-c", here / "compiler_stub.swift", "-o", modules / "compiler.o"], check=True)
    # The tints, badge styles and runs of DocDetail.swift, the ink of CodeEditorInk.swift (without the blocks and the theme, which read the UI)
    # and Value.literal of DemoReplay.swift, as the repository has them, without the files around them.
    doc = lines_of(portable / "DocDetail.swift")
    tints = doc[next(i for i, line in enumerate(doc) if line.startswith("enum EditorTint")):next(i for i, line in enumerate(doc) if line.startswith("struct DocDetail"))]
    ink = lines_of(portable / "CodeEditorInk.swift")
    ink_start = next(i for i, line in enumerate(ink) if line.startswith("struct CodeEditorInk"))
    blocks = next(i for i, line in enumerate(ink) if line.startswith("    func blocks(_ doc: DocDetail)"))
    statics = next(i for i, line in enumerate(ink) if line.startswith("    static func hex(_ value:"))
    replay = lines_of(portable / "DemoReplay.swift")
    literal = replay[next(i for i, line in enumerate(replay) if line.startswith("extension Value {")):]
    (out / "slices.swift").write_text("import Foundation\nimport LoomCompiler\nimport LoomCore\n" + "\n".join(tints + ink[ink_start:blocks] + ink[statics:] + literal) + "\n")
    (out / "main.swift").write_text((here / "driver.swift").read_text())
    subprocess.run([swiftc, "-O", "-package-name", "loom", "-suppress-warnings", "-module-cache-path", out / "cache", "-I", modules, out / "main.swift", out / "slices.swift", here / "tools_stub.swift",
                    portable / "EditorTree.swift", portable / "LibraryBrowser.swift", portable / "LibraryBrowserDocument.swift", portable / "EditorWindowPortable.swift",
                    modules / "core.o", modules / "compiler.o", "-o", swift_program], check=True)
    subprocess.run(["cargo", "build", "--release", "--locked", "-j", "6", "--manifest-path", repo / "rust/tools/Cargo.toml", "--example", "editor_window_dump"],
                   env=dict(os.environ, CARGO_TARGET_DIR=str(out / "target")), check=True)


STRINGS = ["", "a", "Card", "x" * 20, "漢字", "e\u0301" * 6, "👩‍👩‍👧" * 3, "🇩🇪🇫🇷", "a\u0301b\u0308", "שלום", "\r\n", "quote\"d\\", "Ünï", "line\nbreak", "tab\t", "straße", "ǆ", "ﬁ", "İ", "\u0301", "a.b", "probe"]


def double():
    kind = rng.randrange(6)
    if kind == 0:
        return rng.choice([0.0, -0.0, 1.0, -1.0, 0.5, 1e15, 1e16, 1e-4, 1e-5, 1.5e-7, 5e-324, 1.7976931348623157e308, math.inf, math.nan, 0.1, 100.0, 1e22, 0.995, 0.9949999999999999, 0.996, 0.5, 0.004, 254.5 / 255, 1.5])
    if kind == 1:
        return rng.uniform(-1, 2)
    if kind == 2:
        return float(rng.randint(-1000, 1000))
    if kind == 3:
        return rng.uniform(-1, 1) * 10 ** rng.randint(-12, 25)
    if kind == 4:
        return rng.randint(0, 255) / 255 + rng.choice([0, 1e-9, -1e-9])
    return round(rng.uniform(-100, 100), rng.randint(0, 4))


def value(depth=0):
    kind = rng.randrange(10 if depth < 4 else 6)
    if kind == 0:
        return "N"
    if kind == 1:
        return f"B{rng.randint(0, 1)}"
    if kind == 2:
        return f"I{rng.randint(-100000, 100000)}"
    if kind in (3, 4):
        return f"D{bits(double())}"
    if kind == 5:
        return "S" + hexed(rng.choice(STRINGS))
    if kind in (6, 7):
        items = [value(depth + 1) for _ in range(rng.randint(0, 4))]
        return ".".join([f"L{len(items)}", *items])
    keys = rng.sample(["a", "b", "zeta", "Alpha", "é", "10", "9", "key with space", "", "Z", "ab", "e\u0301", "\u00e9", "漢"], rng.randint(0, 4))
    return ".".join([f"R{len(keys)}", *[f"{hexed(k)}.{value(depth + 1)}" for k in keys]])


HEXES = ["#12AB34", "#12ab34", "#12AB3480", "#12ab34ff", "12AB34", "#1234", "#ZZZZZZ", "#", "", "#+12345", "#-00000", "#-0000000", "#+1234567", "#-12345", "#12345G", "##12345", "#１２３４５６", "#12AB34 ", " #12AB34", "#ffffffff", "#00000000", "#00000001", "#12AB345", "#12AB34567", "#0x1234", "#1_2345"]


def tree():
    count = rng.randint(1, 12)
    nodes = []
    depth = 0
    for i in range(count):
        depth = 0 if i == 0 else rng.randint(1, min(depth + 1, 5))
        kind = rng.choice(["vstack", "hstack", "text", "box", "list", "forEach"])
        lazy = rng.choice(["-", "-", "-", "0", "7", "500"])
        nodes.append("/".join([str(depth), kind, hexed(rng.choice(["", "", "a", "title", "漢", "x y"])), str(rng.randint(0, 1)), str(rng.randint(0, 1)), lazy]))
    return ";".join(nodes), count


def entry(index=None):
    name = rng.choice(["probeLeft", "probeRight", "Text", "padding", "straße", "frame", "x", "É", "group.call"])
    qualified = rng.choice([name, "lib." + name, name, ".." + name])
    kind = rng.choice(["pure", "action", "source", "async", "view", "component", "modifier", "stdlib", "timer", "library", "state", "field", "enumCase", "type", "keyword", "token", "string", "value"])
    access = rng.choice(["-", "p", "u", "a"])
    permission = rng.choice(["-", "-", hexed("network"), hexed("files")])
    summary = hexed(rng.choice(STRINGS))
    template = rng.choice(["-", "-", hexed("padding(${1})"), hexed("x")])
    params = "-" if rng.random() < 0.6 else "+".join("~".join([hexed(rng.choice(["a", "b", "width"])), rng.choice(["-", hexed("Int"), hexed("")]), rng.choice(["-", hexed("1"), hexed("")]), str(rng.randint(0, 1))]) for _ in range(rng.randint(1, 3)))
    result = rng.choice(["-", hexed("Int"), hexed("string")])
    return ":".join([hexed(name), hexed(qualified), kind, access, permission, summary, template, params, result])


POOL = []


def sections():
    if rng.random() < 0.1:
        return "-"
    result = []
    for _ in range(rng.randint(1, 3)):
        if not POOL or rng.random() < 0.5:
            POOL.append(entry())
        items = rng.sample(POOL, min(len(POOL), rng.randint(0, 4))) if rng.random() < 0.8 else [entry() for _ in range(rng.randint(0, 3))]
        title = rng.choice(["Document", "straße", "Views", "", "ǆ", "lib é"])
        result.append(".".join([hexed(title), str(rng.randint(0, 1)), rng.choice(["-", hexed("sample"), hexed("other")]), "|".join(items) or "-"]))
    return ";".join(result)


def event():
    kind = rng.choice(["query", "filter", "select", "insert", "close", "other", "query", "filter", "select"])
    if kind == "query":
        args = [rng.choice([f"S{hexed(rng.choice(STRINGS))}", "I1", "N"])] if rng.random() < 0.9 else []
    elif kind in ("filter", "select"):
        args = [rng.choice([f"I{rng.randint(-1, 8)}", f"D{bits(float(rng.randint(-1, 8)))}", f"D{bits(rng.choice([1.5, math.nan, math.inf, 1e19]))}", "B1", "B0", f"S{hexed(str(rng.randint(0, 7)))}", f"S{hexed('x')}", "N", "L0"])] if rng.random() < 0.9 else []
    else:
        args = [rng.choice(["I1", "N"])] if rng.random() < 0.3 else []
    return hexed(kind), f"A{len(args)}" + "".join("." + a for a in args)


def browser_ops():
    ops = []
    for _ in range(rng.randint(1, 14)):
        kind = rng.choice("LLHHHHCFSKINWTPVV")
        if kind == "L":
            ops.append(f"L,{rng.randint(0, 1)},{rng.randint(0, 1)},{rng.randint(0, 1)},{sections() if rng.random() < 0.8 else '='},{rng.randint(0, 1)}")
        elif kind == "H":
            name, arguments = event()
            ops.append(f"H,{name},{arguments},{rng.randint(0, 1)},{sections() if rng.random() < 0.4 else '='}")
        elif kind == "C":
            ops.append("C")
        elif kind == "F":
            ops.append(f"F,{rng.randint(-1, 7)}")
        elif kind == "S":
            ops.append(f"S,{rng.randint(-1, 9)}")
        elif kind == "K":
            ops.append(f"K,{rng.randint(-2, 10)}")
        elif kind == "I":
            ops.append(f"I,{rng.randint(-2, 10)}")
        elif kind == "N":
            ops.append(f"N,{hexed(rng.choice(['probeLeft', 'lib.probeRight', '.padding', 'Text', 'x', 'group.call', '']))},{rng.choice(['-', '-', 'state', 'view', 'modifier', 'pure', 'enumCase'])}")
        elif kind == "W":
            ops.append(f"W,{hexed(rng.choice(STRINGS))},{hexed(rng.choice(STRINGS))},{rng.choice(['all', 'libraries', 'prelude', 'stdlib', 'views', 'modifiers', 'timers'])}")
        elif kind == "T":
            ops.append(f"T,{hexed(rng.choice(STRINGS))}")
        elif kind == "P":
            source = rng.choice(["", "Text(a).", "a.b", "x\u00e9.", "👩‍👩‍👧.", "state a = 1"])
            units = len(source.encode("utf-16-le")) // 2
            ops.append(f"P,{hexed(source)},{rng.randint(0, units)},{entry()}")
        else:
            ops.append(f"V,{rng.randint(0, 1)}")
    return "/".join(ops)


def commands():
    lines = ["PAL 0", "PAL 1"]
    for text in HEXES:
        lines.append(f"PH {hexed(text)}")
    for _ in range(args.cases):
        lines.append(f"PH {hexed(rng.choice(HEXES[:12]) if rng.random() < 0.3 else '#' + ''.join(rng.choice('0123456789abcdefABCDEF+-gG ') for _ in range(rng.choice([5, 6, 6, 7, 8, 8, 9]))))}")
    for _ in range(args.cases):
        alpha = rng.choice([double(), 1.0, 0.5, math.nan, math.inf]) if rng.random() < 0.9 else rng.uniform(-3, 3)
        if alpha < -1e15:
            alpha = -1.0
        lines.append(f"FH {bits(double())} {bits(double())} {bits(double())} {bits(alpha)}")
    for _ in range(args.cases):
        lines.append(f"LP {rng.choice([-1, 0, 1, 2, 3, 5, 8, 12, 14, 20, 40, 100, 1000])} {value()}")
    for _ in range(args.cases // 2):
        spec, count = tree()
        detach = rng.randint(1, count - 1) if count > 1 and rng.random() < 0.6 else "-"
        lines.append(f"TR {spec} {rng.randint(-1, 14)} {detach}")
    for _ in range(args.cases // 2):
        ops = []
        for _ in range(rng.randint(1, 16)):
            kind = rng.choice("rrriix")
            slot = rng.randint(0, 2)
            ops.append(f"r,{slot},{rng.choice(['-', 1, 2])},{rng.randint(0, 1)}" if kind == "r" else f"{kind},{slot}")
        lines.append("TM " + "/".join(ops))
    for _ in range(args.cases):
        lines.append("LB " + browser_ops())
    return lines


if not args.built:
    build()
lines = commands()
(out / "commands.txt").write_text("\n".join(lines) + "\n")
for name, program in (("swift", swift_program), ("rust", rust_program)):
    with open(out / "commands.txt") as source, open(out / f"{name}.txt", "w", encoding="utf-8") as answer:
        subprocess.run([program], stdin=source, stdout=answer, check=True)
swift = read_replies(out, "swift", lines)
rust = read_replies(out, "rust", lines)
differ = [i for i, (a, b) in enumerate(zip(swift, rust)) if a != b]
print(f"{len(lines)} commands, {len(swift)} answers: {len(differ)} differ; lengths {len(swift)} {len(rust)}")
for i in differ[:10]:
    print("command", lines[i][:400])
    print("swift  ", swift[i][:600])
    print("rust   ", rust[i][:600])
sys.exit(1 if differ else 0)
