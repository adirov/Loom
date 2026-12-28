import argparse
import os
import random
import subprocess
import sys
from pathlib import Path

parser = argparse.ArgumentParser(description="Compare the Rust mockups (loom-mockups) with LoomMockups.swift on the names, presentations, changed names, folder lists and the scalars of CharacterSet.alphanumerics.")
parser.add_argument("out", type=Path, help="directory for the build products, the fixture folder and the two answers")
parser.add_argument("--random", type=int, default=3000, help="random commands of each kind")
parser.add_argument("--seed", type=int, default=4622)
parser.add_argument("--built", action="store_true", help="use the two programs of an earlier run")
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
here = Path(__file__).resolve().parent / "mockups"
repo = Path(__file__).resolve().parents[3]
swift_program = out / "swift-mockups"
rust_program = out / "target/release/examples/mockups_dump"
rng = random.Random(args.seed)
fixture = out / "fixtures/mockups"


def hexed(text):
    return text.encode("utf-8", "surrogatepass").hex() if text else "-"


def swift_source():
    # LoomMockups.swift without LoomCore and LoomUI: the library, the state and compile, the watch and the image source are cut out; the rest is verbatim.
    text = (repo / "Sources/LoomTools/Mockups/LoomMockups.swift").read_text(encoding="utf-8")
    text = text.replace("#if DEBUG\n", "").replace("#endif", "").replace("import LoomCore\nimport LoomUI\n", "")

    def cut(text, start, end):
        a = text.index(start)
        return text[:a] + text[text.index(end, a):]

    text = cut(text, "public enum LoomMockupLibrary {", "public final class LoomMockupFolder")
    text = cut(text, "    public func state(", "    public func stamps(")
    text = cut(text, "    public final class Watch {", "}\n\npublic final class LoomMockupImages")
    text = text[: text.index("public final class LoomMockupImages")]
    stubs = ("public struct StubValue { public let asString: String? }\n"
             "public typealias LoomRecord = [String: StubValue]\n")
    return text.replace("import Foundation\n", "import Foundation\n" + stubs, 1)


def build():
    (out / "LoomMockupsPure.swift").write_text(swift_source(), encoding="utf-8")
    (out / "main.swift").write_text((here / "driver.swift").read_text(encoding="utf-8"), encoding="utf-8")
    swiftc = os.environ.get("SWIFTC", "swiftc")
    subprocess.run([swiftc, "-O", "-DDEBUG", "-suppress-warnings", "-module-cache-path", str(out / "cache"), out / "LoomMockupsPure.swift", out / "main.swift", "-o", swift_program], check=True)
    subprocess.run(["cargo", "build", "--release", "--locked", "-j", "6", "--manifest-path", repo / "rust/mockups/Cargo.toml", "--example", "mockups_dump"],
                   env=dict(os.environ, CARGO_TARGET_DIR=str(out / "target")), check=True)


FIXTURE = {
    "Alpha.loom": 'Text("a")', "Alpha.json": '{"name": "x"}', "zeta.loom": "", "Gamma.loom": "", "Gamma.json": "{}",
    "e\u0301.loom": "", "漢字.loom": "", "x-1_2.v1.loom": "", ".hidden.loom": "", "bad name.loom": "", "Beta.LOOM": "",
    "loose.json": "{}", "pic.png": "", "a" * 128 + ".loom": "", "a" * 129 + ".loom": "",
}


def write_fixture():
    fixture.mkdir(parents=True, exist_ok=True)
    for name, text in FIXTURE.items():
        (fixture / name).write_text(text, encoding="utf-8")


NAME_PARTS = ["a", "Z", "5", "-", "_", ".", " ", "/", "\n", "漢", "字", "\u0301", "e\u0301", "👩‍👩‍👧", "é", "\u2028", "\u00b2", "\u2167", "x" * 40, "."]
FLAGS = [None, "modal", "MODAL", "Modal", "page", "push", "PUSH", "x", "Page", "modal "]
METAS = [None, "modal", "Modal", "MODAL", "push", "page", "Page", "x", "modal\u0301"]
FILES = ["a.loom", "a.json", "b.loom", "b.json", "c.png", "d.txt", "漢.loom", ".hidden.loom"]


def random_name(length):
    return "".join(rng.choice(NAME_PARTS) for _ in range(length))


def stamp_spec(rng_files):
    return ",".join(f"{hexed(name)}@{rng.choice([1, 2, 3])}" for name in rng_files) or "-"


def commands():
    lines = []
    lines.append("L " + hexed(str(fixture)))
    for name in list(FIXTURE) + ["Missing", "Alpha", "Beta", "Gamma", ".hidden", "x-1_2.v1", "漢字"]:
        lines.append("F " + hexed(str(fixture)) + " " + hexed(name))
    lines.append("E")
    for name in ["", "a", "-", ".", ".a", "a.", "a b", "é", "e\u0301", "👩‍👩‍👧", "a" * 128, "a" * 129, "\u2028", "漢字", "Ⅷ", "x_y.z"]:
        lines.append("N " + hexed(name))
    for _ in range(args.random):
        lines.append("N " + hexed(random_name(rng.randint(0, 12))))
    for flag in FLAGS:
        for meta in METAS:
            lines.append(f"P {hexed(flag) if flag is not None else '-'} {hexed(meta) if meta is not None else '-'}")
    for _ in range(args.random):
        old = rng.sample(FILES, rng.randint(0, len(FILES)))
        new = rng.sample(FILES, rng.randint(0, len(FILES)))
        lines.append(f"C {stamp_spec(old)} {stamp_spec(new)}")
    lines.append("C - -")
    return lines


if not args.built:
    build()
write_fixture()
lines = commands()
commands_file = out / "commands.txt"
commands_file.write_text("\n".join(lines) + "\n", encoding="utf-8")
for name, program in (("swift", swift_program), ("rust", rust_program)):
    with open(commands_file) as source, open(out / f"{name}.txt", "w") as answer:
        subprocess.run([program], stdin=source, stdout=answer, check=True)
swift = (out / "swift.txt").read_bytes().split(b"\n")
rust = (out / "rust.txt").read_bytes().split(b"\n")
differ = [i for i, (a, b) in enumerate(zip(swift, rust)) if a != b]
kinds = {}
for line in lines:
    kinds[line.split(" ")[0]] = kinds.get(line.split(" ")[0], 0) + 1
print(f"{len(lines)} commands {dict(sorted(kinds.items()))}, {len(swift)} Swift lines, {len(rust)} Rust lines: {len(differ)} differ; byte-identical: {swift == rust}")
for i in differ[:10]:
    print("swift", swift[i][:200])
    print("rust ", rust[i][:200])
sys.exit(1 if differ or len(swift) != len(rust) else 0)
