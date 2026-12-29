import argparse
import json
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

parser = argparse.ArgumentParser(description="Compare the Rust preview logic (variants, sheet and stage layouts, event log, session state, symbols) with the Swift files of Sources/LoomTools/Portable on seeded inputs, byte for byte.")
parser.add_argument("out", type=Path, help="directory for the build products and the two answers")
parser.add_argument("--cases", type=int, default=3000, help="random cases of each kind")
parser.add_argument("--seed", type=int, default=4622)
parser.add_argument("--built", action="store_true", help="use the two programs of an earlier run")
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
here = Path(__file__).resolve().parent / "preview"
repo = Path(__file__).resolve().parents[3]
sources = repo / "Sources"
portable = sources / "LoomTools/Portable"
swift_program = out / "swift-preview"
rust_program = out / "target/release/examples/preview_dump"
rng = random.Random(args.seed)


def hexed(text):
    return text.encode("utf-8", "surrogatepass").hex() if text else "-"


def bits(x):
    return struct.pack(">d", x).hex()


def build():
    sys.path.insert(0, str(repo / "rust/bridge"))
    import swift_bridge

    target = out / "target"
    swiftc = os.environ.get("SWIFTC", "swiftc")
    modules = out / "modules"
    modules.mkdir(exist_ok=True)
    common = [swiftc, "-parse-as-library", "-package-name", "loom", "-suppress-warnings", "-module-cache-path", str(out / "cache")]
    subprocess.run([*common, "-emit-module", "-emit-module-path", modules / "LoomCore.swiftmodule", "-module-name", "LoomCore", "-c", here / "core_stub.swift", "-o", modules / "core.o"], check=True)
    (out / "ui.swift").write_text((here / "ui_stub.swift").read_text() + (sources / "LoomUI/Portable/ElementDiff.swift").read_text())
    subprocess.run([*common, "-emit-module", "-emit-module-path", modules / "LoomUI.swiftmodule", "-module-name", "LoomUI", "-I", modules,
                    "-c", out / "ui.swift", "-o", modules / "ui.o"], check=True)
    # The device presets of EditorTheme.swift and Value.literal of DemoReplay.swift, as the repository has them, without the files around them.
    theme = (portable / "EditorTheme.swift").read_text().split("\n")
    first = next(i for i, line in enumerate(theme) if line.startswith("public enum LoomPreviewFrameStyle"))
    last = next(i for i, line in enumerate(theme) if line.startswith("public final class LoomEditorLayoutStore"))
    replay = (portable / "DemoReplay.swift").read_text().split("\n")
    start = next(i for i, line in enumerate(replay) if line.startswith("extension Value {"))
    (out / "slices.swift").write_text("import CLoomBridge\nimport Foundation\n" + "\n".join(theme[first:last]) + "\nimport LoomCore\n" + "\n".join(replay[start:]) + "\n")
    (out / "main.swift").write_text((here / "driver.swift").read_text())
    graphics = ["-Xfrontend", "-import-module", "-Xfrontend", "CoreGraphics"] if sys.platform == "darwin" else []
    subprocess.run([swiftc, *graphics, *swift_bridge.include(target), "-O", "-package-name", "loom", "-suppress-warnings", "-module-cache-path", out / "cache", "-I", modules, out / "main.swift", out / "slices.swift", here / "scenario_stub.swift",
                    portable / "PreviewVariants.swift", portable / "PreviewSheetLayout.swift", portable / "PreviewStageLayout.swift", portable / "PreviewPaneModel.swift", portable / "ToolError.swift",
                    modules / "core.o", modules / "ui.o", *swift_bridge.library(target), "-o", swift_program], check=True)
    subprocess.run(["cargo", "build", "--release", "--locked", "-j", "6", "--manifest-path", repo / "rust/tools/Cargo.toml", "--example", "preview_dump"],
                   env=dict(os.environ, CARGO_TARGET_DIR=str(out / "target")), check=True)


STRINGS = ["", "a", "Card", "x" * 47, "x" * 48, "x" * 49, "y" * 60, "漢字", "e\u0301" * 30, "👩‍👩‍👧" * 20, "🇩🇪🇫🇷" * 15, "a\u0301b\u0308" * 20, "שלום", "\r\n" * 30, "quote\"d\\", "Ünï"]
SKINS = ["builtin", "all", "zinc", "amber", "pink", 3, None, "", "ZINC"]
THEMES = ["light", "dark", "both", "sepia", 5, None, True]
SCALES = [0.5, 1, 2, 3, 0.4, 3.1, True, "x", 1.25, None]
SIZES = [0, 1, 2048, 2049, 500.5, 320, 700, True, None, "9", -1]
SCENARIOS = ["default", "wide", "missing", 3, None]
SCENARIO_FILE = {"theme": "dark", "width": 320, "height": 200, "scenarios": {"wide": {"width": 640, "theme": "light"}, "default": {"height": 250}}}


def variant():
    item = {}
    for key, pool in (("skin", SKINS), ("theme", THEMES), ("scale", SCALES), ("width", SIZES), ("height", SIZES), ("label", STRINGS), ("scenario", SCENARIOS)):
        if rng.random() < 0.45:
            item[key] = rng.choice(pool)
    if rng.random() < 0.3:
        item["edits"] = rng.choice([[{"new": "+one"}, {"new": "é"}], [], "text", [1], [{"x": 1}], None, [{"new": "+a"}]])
    return item


def rows(count):
    result = []
    for i in range(count):
        row = {"id": rng.choice(["a", "b", "title", "c"]), "kind": rng.choice(["text", "box"]), "frame": [rng.choice([0, 5, 10.5]), rng.choice([0, 20]), rng.choice([100, 120]), rng.choice([20, 40])]}
        if rng.random() < 0.7:
            row["text"] = rng.choice(["Hello", "Updated", "é", ""])
        if rng.random() < 0.3:
            row["visible"] = rng.choice([1, 0])  # not true and false: NSDictionary.isEqual of swift-corelibs-foundation calls two equal booleans different
        if rng.random() < 0.4:
            row["style"] = {"foreground": rng.choice(["#ff0000", "#00ff00", "#ff0001"]), "radius": rng.choice([0, 4, 4.5])}
        if rng.random() < 0.15:
            row["more"] = True
        if rng.random() < 0.3:
            row["path"] = rng.choice(["0", "0/1", "1"])
        result.append(row)
    return result


def double():
    kind = rng.randrange(8)
    if kind == 0:
        return rng.choice([0.0, -0.0, 1.0, -1.0, 0.5, 1e15, 1e16, 9007199254740992.0, 1e-4, 1e-5, 1.5e-7, 123456789012345678.0, 5e-324, 1.7976931348623157e308, math.inf, -math.inf, math.nan, 0.1, 100.0, 1e22, 1e21, 1.2345e-5])
    if kind == 1:
        return rng.uniform(-1000, 1000)
    if kind == 2:
        return float(rng.randint(-10**6, 10**6))
    if kind == 3:
        return rng.uniform(-1, 1) * 10 ** rng.randint(-12, 25)
    if kind == 4:
        return struct.unpack(">d", rng.getrandbits(64).to_bytes(8, "big"))[0]
    if kind == 5:
        return rng.randint(1, 10**17) * 10.0 ** rng.randint(-20, 5)
    return round(rng.uniform(-100, 100), rng.randint(0, 4))


def value(depth=0):
    kind = rng.randrange(10 if depth < 3 else 6)
    if kind == 0:
        return "N"
    if kind == 1:
        return f"B{rng.randint(0, 1)}"
    if kind == 2:
        return f"I{rng.randint(-100000, 100000)}"
    if kind in (3, 4):
        return f"D{bits(double())}"
    if kind == 5:
        return "S" + hexed(rng.choice(["secret", "a", "", "q\"uo\\te", "line\nbreak", "漢", "tab\t", "secret ", "x" * 5]))
    if kind in (6, 7):
        items = [value(depth + 1) for _ in range(rng.randint(0, 3))]
        return ".".join([f"L{len(items)}", *items])
    keys = rng.sample(["a", "b", "zeta", "Alpha", "é", "10", "9", "key with space", ""], rng.randint(0, 4))
    return ".".join([f"R{len(keys)}", *[f"{hexed(k)}.{value(depth + 1)}" for k in keys]])


def tiles(max_count=12):
    return [(rng.choice([1, 40, 50, 120, 290, 300, 400, 520, 521, 800, 1040, 2048]), rng.choice([1, 40, 90, 300, 600, 760, 761, 1900, 3040])) for _ in range(rng.randint(1, max_count))]


def pair_list(items):
    return ",".join(f"{w}x{h}" for w, h in items)


def commands():
    lines = []
    for _ in range(args.cases):
        lines.append(f"DD {bits(double())}")
    for _ in range(args.cases):
        variants = [variant() for _ in range(rng.choice([0, 1, 1, 2, 3, 5, 7, 13]))]
        scenario = hexed(json.dumps(SCENARIO_FILE)) if rng.random() < 0.5 else "-"
        skins = hexed(rng.choice(["zinc,amber", "amber,zinc,mist", "", "b,a,c"])) if rng.random() < 0.9 else "-"
        lines.append(f"V {hexed(json.dumps(variants, ensure_ascii=rng.random() < 0.5))} {scenario} {skins}")
    for text in ['[]', '[{}]', ' \n[{"a":1}]', '{"not":"array"}', 'not json', '[1]', '[{"a":1},2]', '[[]]', '[{"a":', '[{"a":1}] x', '["a"]']:
        lines.append(f"DV {hexed(text)}")
    for _ in range(300):
        lines.append(f"TL {hexed(rng.choice(STRINGS))} {bits(rng.choice([1, 2, 0.5, 1.5, 3, 1.25, 1e-5, 2.5e16]))} {bits(rng.choice([360, 640, 300.7, 0, 1e6, 99.99]))} {bits(rng.choice([640, 480, 1, 17.2]))}")
    for _ in range(args.cases // 3):
        tilelist = [(f"{hexed(rng.choice(STRINGS[:8]))}", hexed(json.dumps(rows(rng.randint(0, 3))))) for _ in range(rng.randint(0, 4))]
        lines.append("RP " + (" ".join(f"{a}:{b}" for a, b in tilelist) or "-"))
    for _ in range(args.cases // 3):
        variants = [variant() for _ in range(rng.randint(1, 4))]
        variants = [{k: v for k, v in item.items() if k in ("skin", "theme", "label")} for item in variants]
        sizes = pair_list(tiles(3))
        compose = rng.choice(["nil", "empty", hexed("png"), hexed("\x89PNG")])
        lines.append(f"AS {hexed(json.dumps(variants))} {sizes} {compose} -")
    lines.append(f"AS {hexed(json.dumps([{'theme': 'both'}]))} 300x200,100x100 {hexed('png')} {hexed(str(out / 'sheet.png'))}")
    for _ in range(args.cases):
        lines.append("SL " + pair_list(tiles()))
    lines.append("SL " + pair_list([(800, 600), (120, 1900), (520, 760), (2048, 90), (300, 300)]))
    lines.append("SL " + pair_list([(400, 300)] * 4))
    for _ in range(args.cases):
        lines.append(f"SF {bits(rng.choice([0, 1, 2000, 2001, 4000, math.inf, math.nan, -5, 1e9, 3999.5]))} {bits(rng.choice([10, 1000, 1, 0, 4000]))} {bits(rng.choice([1, 2, 0.5, 3, 0]))} " + (pair_list([(4000, 2000)] * rng.randint(0, 3)) or "-"))
    for _ in range(args.cases * 2):
        sizes = [0, 1, 100, 119.5, 120, 300, 336, 337.5, 400, 600, 900, 1000.25, 1440]
        pw = "-" if rng.random() < 0.4 else bits(rng.choice([0, 100, 320, 380, 480, 640, 700, 150.5]))
        lines.append(f"ST {bits(rng.choice(sizes))} {bits(rng.choice(sizes))} {rng.randrange(9)} {pw} {bits(rng.choice([0.5, 0.75, 1, 1.15, 1.5, 2, 0.3, 3, 0.3333]))}")
    for _ in range(300):
        lines.append(f"SZ {bits(rng.choice([0, 0.5, 1.15, 9, -3, 0.49999, 2.0001, math.inf, math.nan]) if rng.random() < 0.6 else rng.uniform(0, 3))}")
        width = "-" if rng.random() < 0.2 else bits(rng.choice([320, 380.9, 479.1, 640, 500, 321, 319.01, 639.5, 0, 1e9, 379.0001]))
        lines.append(f"SP {width} {rng.randrange(9)}")
    for _ in range(args.cases):
        v = lambda: bits(rng.choice([-40, 0, 8, 10, 100, 120, 200, 400, 600, 880, 7.5, 33.3]))
        lines.append(f"SI {v()} {v()} {v()} {v()} {v()} {v()} {bits(rng.choice([200, 900, 100, 20]))} {bits(rng.choice([600, 100, 40]))}")
        lines.append(f"SQ {v()} {bits(rng.choice([200, 900, 100, 20, 0]))} {bits(rng.choice([600, 100, 40]))}")
    for _ in range(args.cases):
        ops = []
        for _ in range(rng.randint(1, 14)):
            kind = rng.random()
            if kind < 0.2:
                ops.append(f"m,{rng.choice([-3, -1, 0, 1, 2, 3, 5, 200])}")
            elif kind < 0.27:
                ops.append("c")
            else:
                arguments = [value() for _ in range(rng.randint(0, 3))]
                ops.append(f"a,{bits(rng.choice([0, 1, 2.5, 1.7e9, -4]))},{rng.randint(0, 1)},{hexed(rng.choice(['emit', 'tap', '']))}," + ".".join([f"A{len(arguments)}", *arguments]))
        lines.append("EV " + "/".join(ops))
    for _ in range(args.cases):
        ops = []
        for _ in range(rng.randint(1, 12)):
            source, ident = hexed(rng.choice(["first", "second", "", "é"])), rng.randint(1, 3)
            kind = rng.choice("EEEARFSZ")
            if kind == "E":
                consent = "A" if rng.random() < 0.5 else f"B,{hexed(rng.choice(['Title', '']))},{hexed('Detail')}"
                if consent == "A":
                    consent = "A,-,-"
                ops.append(f"E,{source},{ident},{rng.randint(0, 1)},{rng.choice(['~', hexed('bad'), '-'])},{consent}")
            elif kind in "AR":
                ops.append(f"{kind},{source},{ident}")
            elif kind == "F":
                ops.append(f"F,{hexed(rng.choice(['bad', 'plain', '']))},{rng.choice([0, 3, -1])},{rng.choice([0, 7])}")
            else:
                ops.append(kind)
        lines.append("SS " + "/".join(ops))
    sizes = ["24", "1", "128", "0", "129", "1e1", "0x10", "0x1p4", "0X8.8", "inf", "nan", "-5", "+5", "5.", ".5e1", "1_0", "24.5", "0x", " 5", "5 ", "1e2", "99999999999999999999"]
    for _ in range(args.cases):
        parts = ["symbol", rng.choice(["star", "", "a b", "é", "x" * 115, "x" * 116]), rng.choice(sizes), rng.choice(["gray", "red", "", "gray "])]
        if rng.random() < 0.15:
            parts.append(rng.choice(["extra", ""]))
        if rng.random() < 0.1:
            parts.pop(rng.randrange(len(parts)))
        key = ":".join(parts)
        if rng.random() < 0.05:
            key = key.replace("symbol", rng.choice(["icons", "Symbol", ""]), 1)
        lines.append(f"SY {hexed(key)}")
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
    print("command", lines[i][:200])
    print("swift  ", swift[i][:300])
    print("rust   ", rust[i][:300])
sys.exit(1 if differ else 0)
