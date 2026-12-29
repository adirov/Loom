import argparse
import os
import random
import subprocess
import sys
from pathlib import Path

parser = argparse.ArgumentParser(description="Compare the Rust code editor with the Swift files it replaced, taken from the Git history, on seeded edit scripts, byte for byte.")
parser.add_argument("out", type=Path, help="directory for the build products and the two answers")
parser.add_argument("--scripts", type=int, default=400, help="edit scripts, each on a text of its own")
parser.add_argument("--steps", type=int, default=120, help="edits in a script")
parser.add_argument("--seed", type=int, default=4622)
parser.add_argument("--strict-search", action="store_true", help="count the matches of a search among the failures")
parser.add_argument("--built", action="store_true", help="use the two programs of an earlier run")
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
here = Path(__file__).resolve().parent / "code_editor"
repo = Path(__file__).resolve().parents[3]
REFERENCE = "c4b434d76a2a9b5847fd49352e8a6305efb226e7"
swift_program = out / "swift-reference"
rust_program = out / "target/release/examples/dump"
rng = random.Random(args.seed)

LOOM = 'import ui\nstate total = 1\nstate name = "a"\n\ncomponent Card(title, note) {\n    VStack(spacing: 5%) {\n        Text("\\(title) of \\(total + 1)").color("#FF8800").padding(4.5)\n        ui.card(total, $name).padding(true) // total and name\n        /* note\n           over lines */\n        Text("漢字 \\"quoted\\" 👩‍👩‍👧 e\u0301").font(.body)\n    }\n}\nlet שלום = [total, 1_000, .left]\n'
JSON = '{\n  "key": "a\\"b", "n": -1.5e+3,\n  "漢": [true, null, "👩‍👩‍👧"]\n}\n'
PLAIN = "Say (hello) to the \"world\"\n  indent [here]\r\n\ttabbed {text}\n"
LOOM_PARTS = ["a", "total", "name", " ", "\t", '"', '"""', "/*", "*/", "//", "\\", "\\(", "(", ")", "{", "}", "[", "]", ".", ",", "$", "5%", "#", "\n", "\r\n", "\r",
              "state ", "state\n", "ui.", ";", "漢", "👩‍👩‍👧", "\u0301", "e\u0301", "é", "שלום", "السلام", "1.5", "\u2028", "\u0085", "👍", "🏽", "🇫", "🇷", "\u200d", "\ufe0f", "क", "\u094d",
              "word_1", "Ünï", "İ", "ß", "Σ", "\n\nstate total\n\n", 'Text("x")\nstate b = 2\n// c\n']
JSON_PARTS = ["a", '"', "\\", ":", ",", "1", "-", "true", "null", "\n", "\\\n", "\r\n", " ", "{", "}", "[", "]", "漢", "👩‍👩‍👧", "\u0301", "שלום", '{"a": 1,\n"b": [2]}\n']
PLAIN_PARTS = ["a", " ", "\t", "\n", "\r\n", "(", ")", "[", "]", "{", "}", '"', "\\", "'", "é", "👍", "\u0301", "word", "import ui\n", "// c\n", "//"]
CORPUS = {"loom": (LOOM, LOOM_PARTS), "json": (JSON, JSON_PARTS), "plain": (PLAIN, PLAIN_PARTS)}
QUERIES = ["total", "T", "e", '"', "漢", "5%", "a", "é", "ss", "σ", "i", "state", "\u0301", "ui", "()", "👍", "x y", "İ", "\n"]
MOVES = ["left", "right", "wordLeft", "wordRight", "lineStart", "lineEnd", "start", "end"]
SNIPPETS = ['Text("")', "Slider(value: 1)", "Divider()", "VStack {  }", "Text", 'Image(name: "")', "a(b: c)", '"" (', "f()x"]
LIBRARIES = ["ui", "Kit", "layout"]


def hexed(text):
    return text.encode("utf-8", "surrogatepass").hex() if text else "-"


def part(parts):
    return rng.choice(parts)


def per():
    return rng.randint(0, 1000)


def pieces(parts, count):
    return "".join(part(parts) for _ in range(count))


def script(syntax):
    source, parts = CORPUS[syntax]
    start = rng.choice([source, source * 2, pieces(parts, rng.randint(0, 12)), source[: rng.randint(0, len(source))], ""])
    lines = [f"S {syntax} {hexed(start)} {hexed(rng.choice(QUERIES))}"]
    for _ in range(args.steps):
        roll = rng.randint(0, 99)
        if roll < 14:
            lines.append(f"sel {per()} {rng.choice([0, 0, 0, 1, 2, 5, 12, 700])}")
        elif roll < 40:
            lines.append(f"type {hexed(part(parts))}")
        elif roll < 48:
            lines.append("nl")
        elif roll < 52:
            lines.append("indent")
        elif roll < 62:
            lines.append(f"ins {hexed(pieces(parts, rng.randint(0, 3)))} {per()} {rng.choice([0, 0, 1, 3, 12])}")
        elif roll < 64:
            lines.append(f"insel {hexed(part(parts))}")
        elif roll < 74:
            lines.append(f"del {rng.choice(MOVES[:6])}")
        elif roll < 82:
            lines.append(f"mov {rng.choice(MOVES)} {rng.randint(0, 1)}")
        elif roll < 85:
            lines.append(f"head {per()} {rng.randint(0, 1)}")
        elif roll < 88:
            lines.append("cmt")
        elif roll < 90:
            lines.append(f"snip {hexed(rng.choice(SNIPPETS))}")
        elif roll < 92 and syntax != "loom":
            lines.append(f"imp {hexed(rng.choice(LIBRARIES))}")
        elif roll < 96:
            lines.append("undo")
        elif roll < 99:
            lines.append("redo")
        else:
            lines.append(f"reset {hexed(pieces(parts, rng.randint(0, 10)))}")
    return lines


def pure_cases():
    cases = []
    for snippet in SNIPPETS + [pieces(LOOM_PARTS, 4) for _ in range(30)]:
        cases.append(f"P caret {hexed(snippet)}")
    for _ in range(300):
        old = pieces(LOOM_PARTS[:30], rng.randint(0, 8))
        new = old if rng.random() < 0.1 else pieces(LOOM_PARTS[:30], rng.randint(0, 8))
        if rng.random() < 0.5 and old:
            at = rng.randint(0, len(old))
            new = old[:at] + part(LOOM_PARTS) + old[at:]
        cases.append(f"P lines {hexed(old)} {hexed(new)}")
    labels = ["title", "time", "other", "Tür", "ΣΑΣ", "İx", "漢字"]
    for _ in range(300):
        text = pieces(JSON_PARTS + ['"name":"', '\\"', "ti", "Ti", "\u2028"], rng.randint(0, 8))
        units = len(text.encode("utf-16-le")) // 2
        cursor = rng.choice([units, rng.randint(0, units), -1, units + 1])
        cases.append(f"P json {hexed(text)} {cursor} {','.join(hexed(label) for label in rng.sample(labels, rng.randint(0, 4))) or '-'}")
    for _ in range(300):
        text = pieces(LOOM_PARTS[:30] + ["x", "Text", "é", "\u0301"], rng.randint(0, 12))
        places = " ".join(f"{rng.randint(0, 5)} {rng.randint(0, 12)} {rng.randint(0, 1)}" for _ in range(rng.randint(0, 4)))
        cases.append(f"P diag {hexed(text)} {places}".rstrip())
    return cases


def reference(path):
    source = subprocess.run(["git", "-C", repo, "show", f"{REFERENCE}:{path}"], check=True, capture_output=True).stdout
    file = out / "reference" / Path(path).name
    file.parent.mkdir(exist_ok=True)
    file.write_bytes(source)
    return file


def build():
    swiftc = os.environ.get("SWIFTC", "swiftc")
    modules = out / "modules"
    modules.mkdir(exist_ok=True)
    common = [swiftc, "-parse-as-library", "-package-name", "loom", "-suppress-warnings", "-module-cache-path", str(out / "cache")]
    subprocess.run([*common, "-emit-module", "-emit-module-path", modules / "LoomCompiler.swiftmodule", "-module-name", "LoomCompiler", "-c", here / "stub.swift", "-o", modules / "stub.o"], check=True)
    subprocess.run([*common, "-emit-module", "-emit-module-path", modules / "LoomGeometry.swiftmodule", "-module-name", "LoomGeometry", "-c", reference("Sources/LoomGeometry/PrefixEnd.swift"), "-o", modules / "geometry.o"], check=True)
    # CodeBuffer uses the pure Swift character boundaries of LoomTextEdit, not its field editing or Rust bridge.
    # Take the original declarations through after(), omitting only the unused undoDepth (which needs pendingUndo).
    edit = reference("Sources/LoomCore/LoomTextEdit.swift").read_text(encoding="utf-8")
    start = edit.index("public struct LoomTextEdit: ")
    undo_depth = edit.index("    public var undoDepth:", start)
    resume = edit.index("\n", undo_depth) + 1
    end = edit.index("    public func pasted(", resume)
    (out / "LoomTextEdit.swift").write_text(edit[start:undo_depth] + edit[resume:end] + "}\n", encoding="utf-8")
    subprocess.run([*common, "-O", "-emit-module", "-emit-module-path", modules / "LoomCore.swiftmodule",
                    "-module-name", "LoomCore", "-c", out / "LoomTextEdit.swift", "-o", modules / "core.o"], check=True)
    (out / "main.swift").write_text((here / "driver.swift").read_text())
    names = ["CodeBuffer", "CodeTyping", "CodeMarks", "CodeMatches", "LineOffsetIndex"]
    sources = [reference(f"Sources/LoomTools/Portable/{name}.swift") for name in names] + [reference("Sources/LoomCore/ExactEdits.swift")]
    subprocess.run([swiftc, "-O", "-package-name", "loom", "-suppress-warnings", "-module-cache-path", out / "cache", "-I", modules, out / "main.swift", *sources, modules / "stub.o", modules / "geometry.o", modules / "core.o", "-o", swift_program], check=True)
    subprocess.run(["cargo", "build", "--release", "--locked", "-j", "4", "--manifest-path", repo / "rust/code-editor/Cargo.toml", "--example", "dump"],
                   env=dict(os.environ, CARGO_TARGET_DIR=str(out / "target")), check=True)


if not args.built:
    build()
lines = []
for index in range(args.scripts):
    lines += script(["loom", "loom", "json", "plain"][index % 4])
lines += pure_cases()
text = "\n".join(lines) + "\n"
answers = {}
(out / "script.txt").write_text(text)
for name, program in (("swift", swift_program), ("rust", rust_program)):
    run = subprocess.run([program], input=text, text=True, capture_output=True, timeout=1800)
    (out / f"{name}.txt").write_text(run.stdout)
    if run.returncode != 0:
        done = run.stdout.count("\n")
        step = lines[done][:300] if done < len(lines) else "<after the last command>"
        sys.exit(f"{name} stopped with {run.returncode} after {done} steps, at: {step}\n{run.stderr[-1500:]}")
    replies = run.stdout.split("\n")
    if not run.stdout.endswith("\n"):
        sys.exit(f"{name} returned {run.stdout.count(chr(10))} complete replies for {len(lines)} commands, without a final newline")
    replies.pop()
    if len(replies) != len(lines):
        sys.exit(f"{name} returned {len(replies)} replies for {len(lines)} commands")
    for index, (command, reply) in enumerate(zip(lines, replies)):
        if not reply.strip() and not command.startswith("P lines "):
            sys.exit(f"{name} returned an empty reply for command {index + 1}: {command[:300]}")
    answers[name] = replies
inputs = lines
SEARCH = ("mi=", "mw=")


def fields(line):
    return line.split(" ")


def differing(a, b, search):
    return [(x, y) for x, y in zip(fields(a), fields(b)) if x != y and (search is None or x.startswith(SEARCH) == search)]


pairs = list(zip(answers["swift"], answers["rust"]))
differences = [index for index, (a, b) in enumerate(pairs) if differing(a, b, False) or (len(fields(a)) != len(fields(b)))]
searches = [index for index, (a, b) in enumerate(pairs) if differing(a, b, True)]
pure = sum(1 for line in lines if line.startswith("P "))
print(f"{len(lines) - pure} steps in {args.scripts} scripts and {pure} pure cases: {len(differences)} differ")
print(f"search matches: {len(searches)} steps differ (strict with --strict-search)")
search_examples = searches[:8] if args.strict_search else []
for index in sorted(set(differences[:8]).union(search_examples)):
    print(f"\nstep {index + 1}: {inputs[index][:200]}")
    for a, b in differing(*pairs[index], None if index in search_examples else False):
        print(f"  swift {a[:300]}\n  rust  {b[:300]}")
sys.exit(1 if differences or (args.strict_search and searches) else 0)
