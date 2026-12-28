import argparse
import ast
import os
import random
import subprocess
import sys
from pathlib import Path

parser = argparse.ArgumentParser(description="Compare the Rust highlighter of the code editor with CodeHighlight.swift on the tokens of the .loom files of the repository and on seeded edits.")
parser.add_argument("out", type=Path, help="directory for the build products and the two answers")
parser.add_argument("--edits", type=int, default=40, help="edits of each file")
parser.add_argument("--seed", type=int, default=4622)
parser.add_argument("--random-scripts", type=int, default=300, help="scripts of edits on the sample texts")
parser.add_argument("--built", action="store_true", help="use the two programs of an earlier run")
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
here = Path(__file__).resolve().parent / "code_highlight"
repo = Path(__file__).resolve().parents[3]
sources = repo / "Sources"
swift_program = out / "swift-highlight"
rust_program = out / "target/release/examples/highlight_dump"
rng = random.Random(args.seed)

LOOM = ast.literal_eval((here.parent / "code_editor.py").read_text(encoding="utf-8").split("LOOM = ")[1].split("\n")[0])
JSON = '{\n  "key": "a\\"b", "n": -1.5e+3,\n  "漢": [true, null, "👩‍👩‍👧"]\n}\n'
LOOM_PARTS = ["a", "total", "name", " ", "\t", '"', '"""', "/*", "*/", "//", "\\", "\\(", "(", ")", "{", "}", ".", "$", "5%", "#", "\n", "\r\n", "\r",
              "state ", "state\n", "state a", "ui.", ";", "漢", "👩‍👩‍👧", "\u0301", "e\u0301", "שלום", "السلام", "1.5", "\u2028", "12px", "\n\nstate total\n\n",
              'Text("x")\nstate b = 2\n// c\n', "x"]
JSON_PARTS = ["a", '"', "\\", ":", ",", "1", "-", "true", "null", "\n", "\\\n", "\r\n", " ", "漢", "👩‍👩‍👧", "\u0301", "שלום", '{"a": 1,\n"b": [2]}\n']


def hexed(text):
    return text.encode("utf-8", "surrogatepass").hex() if text else "-"


def build():
    swiftc = os.environ.get("SWIFTC", "swiftc")
    modules = out / "modules"
    modules.mkdir(exist_ok=True)
    syntax = (sources / "LoomCompiler/Syntax.swift").read_text(encoding="utf-8").split("\n")
    api = (sources / "LoomCompiler/SyntaxAPI.swift").read_text(encoding="utf-8").split("\n")
    head = next(i for i, line in enumerate(syntax) if line.startswith("indirect enum ExprAST"))
    tail = next(i for i, line in enumerate(api) if "public static func diagnose" in line)
    compiler = out / "compiler.swift"
    # The lexer and the token functions of LoomCompiler, as the repository has them, without the compiler around them.
    compiler.write_text((here / "compiler_head.swift").read_text(encoding="utf-8") + "\n".join(syntax[2:head]) + "\n" + "\n".join(line for line in api[2:tail] if not line.startswith("import")) + "\n}\n", encoding="utf-8")
    common = [swiftc, "-parse-as-library", "-package-name", "loom", "-suppress-warnings", "-module-cache-path", str(out / "cache")]
    subprocess.run([*common, "-emit-module", "-emit-module-path", modules / "LoomCompiler.swiftmodule", "-module-name", "LoomCompiler", "-c", compiler, "-o", modules / "compiler.o"], check=True)
    subprocess.run([*common, "-emit-module", "-emit-module-path", modules / "LoomGeometry.swiftmodule", "-module-name", "LoomGeometry", "-c", sources / "LoomGeometry/PrefixEnd.swift", "-o", modules / "geometry.o"], check=True)
    (out / "main.swift").write_text((here / "driver.swift").read_text(encoding="utf-8"), encoding="utf-8")
    portable = sources / "LoomTools/Portable"
    subprocess.run([swiftc, "-O", "-package-name", "loom", "-suppress-warnings", "-module-cache-path", out / "cache", "-I", modules, out / "main.swift", here / "stub.swift",
                    portable / "CodeHighlight.swift", portable / "LineOffsetIndex.swift", modules / "compiler.o", modules / "geometry.o", "-o", swift_program], check=True)
    subprocess.run(["cargo", "build", "--release", "--locked", "-j", "4", "--manifest-path", repo / "rust/code-editor/Cargo.toml", "--example", "highlight_dump"],
                   env=dict(os.environ, CARGO_TARGET_DIR=str(out / "target")), check=True)


def script(syntax, source, parts, libraries, edits):
    lines = [f"S {syntax} {libraries} {hexed(source)}"]
    for _ in range(edits):
        piece = "".join(rng.choice(parts) for _ in range(rng.choice([0, 1, 1, 2, 3])))
        lines.append(f"E {rng.randint(0, 1000)} {rng.choice([0, 0, 0, 5, 20, 60, 300])} {hexed(piece)}")
    return lines


if not args.built:
    build()
files = sorted(p for p in repo.rglob("*.loom") if "rust/target" not in str(p) and ".build" not in p.parts)
lines = []
for path in files:
    text = path.read_text(encoding="utf-8", errors="replace")
    lines += script("loom", text, LOOM_PARTS, "ui,Kit", args.edits)
for _ in range(args.random_scripts):
    lines += script("loom", rng.choice([LOOM, LOOM * 6, "".join(rng.choice(LOOM_PARTS) for _ in range(rng.randint(0, 30)))]), LOOM_PARTS, "ui", 80)
    lines += script("json", rng.choice([JSON, JSON * 6]), JSON_PARTS, "-", 80)
if not lines:
    sys.exit("no code highlighting commands were generated")
commands = out / "commands.txt"
commands.write_text("\n".join(lines) + "\n", encoding="utf-8")
# A reset writes one line; an edit writes three, in this order.
expected = [kinds for command in lines for kinds in (("A",) if command.startswith("S ") else ("C", "RF", "W"))]
answers = {}
for name, program in (("swift", swift_program), ("rust", rust_program)):
    with commands.open(encoding="utf-8") as source, (out / f"{name}.txt").open("w", encoding="utf-8") as answer:
        subprocess.run([program], stdin=source, stdout=answer, check=True)
    text = (out / f"{name}.txt").read_text(encoding="utf-8")
    if not text.endswith("\n"):
        sys.exit(f"{name} returned an unterminated reply stream for {len(lines)} commands")
    replies = text.split("\n")[:-1]
    if len(replies) != len(expected):
        sys.exit(f"{name} returned {len(replies)} reply lines, expected {len(expected)} for {len(lines)} commands")
    for i, (reply, kinds) in enumerate(zip(replies, expected)):
        kind, separator, payload = reply.partition(" ")
        if len(kind) != 1 or kind not in kinds or not separator or not payload.strip():
            sys.exit(f"{name} reply line {i + 1}: expected {kinds}, got {reply[:200]!r}")
    answers[name] = replies
swift, rust = answers["swift"], answers["rust"]
differ = [i for i, (a, b) in enumerate(zip(swift, rust)) if a != b]
print(f"{len(files)} .loom files, {len(lines)} commands, {len(swift)} answers: {len(differ)} differ; lengths {len(swift)} {len(rust)}")
for i in differ[:10]:
    print("swift", swift[i][:200])
    print("rust ", rust[i][:200])
sys.exit(1 if differ else 0)
