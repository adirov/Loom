import argparse
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile


TARGETS = ["compiler", "runtime", "json", "regex", "date", "vm"]
FILES = ["audioPayload", "shader", "spelling", "zstandard", "soundFile", "aseprite", "modelPayload", "gltf"]
SEEDS = [7, 4269, 0x10AD, 2**64 - 1]


def between(text, start, end, name):
    a = text.index(start)
    b = text.index(end, a)
    return text[a:b]


def harness(repo):
    fuzz = (repo / "Sources/LoomFuzz/Fuzz.swift").read_text(encoding="utf-8")
    grammar = (repo / "Sources/LoomFuzz/Grammar.swift").read_text(encoding="utf-8")
    expr = (repo / "Sources/LoomCore/Expr.swift").read_text(encoding="utf-8")
    rng = between(fuzz, "public struct LoomFuzzRng {", "public enum LoomFuzz {", "rng")
    samples = between(fuzz, "    static let pluginSample", "    static let corpus", "samples")
    mutate = between(fuzz, "    static func mutate(_ valid", "    static let tokens", "mutate")
    random = between(fuzz, "    static let tokens", "    public static func exercise", "random")
    cases = between(fuzz, "        case .compiler:", "        case .modelPayload:", "cases")
    unary = between(expr, "public enum UnaryOp", "\n", "unary")
    binary = between(expr, "public enum BinaryOp", "\npublic enum Builtin", "binary")
    builtin = between(expr, "public enum Builtin", "    public var isInternal", "builtin") + "}\n"
    return f"""import Foundation
{rng}
{unary}
{binary}
{builtin}
indirect enum Value {{ case null, bool(Bool), int(Int), double(Double), string(String), list([Value]), record([String: Value]) }}
enum Instr {{ case push(Value), slot(Int32), local(Int32), field(String), index, unary(UnaryOp), binary(BinaryOp), jump(Int32), jumpIfFalse(Int32), shortCircuit(BinaryOp, Int32), call(Builtin, UInt8), concat(UInt16), makeList(UInt16), makeRecord([String]) }}
struct Expr {{ var code: [Instr] }}
{grammar}
enum Target: String {{ case compiler, runtime, json, regex, date, vm }}
enum LoomFuzz {{
{samples}
    static var regressionSources: [String] = []
{mutate}
{random}
    static func input(_ target: Target, seed: UInt64, iteration: Int) -> Data {{
        var rng = LoomFuzzRng(seed: seed, iteration: iteration)
        switch target {{
{cases}
        }}
    }}
}}

func hex(_ bytes: [UInt8]) -> String {{ bytes.map {{ String(format: "%02x", $0) }}.joined() }}

func describe(_ value: Value) -> String {{
    switch value {{
    case .null: return "n"
    case .bool(let b): return b ? "t" : "f"
    case .int(let i): return "i\\(i)"
    case .double(let d): return "d" + String(format: "%016llx", d.bitPattern)
    case .string(let s): return "s" + hex(Array(s.utf8))
    case .list(let items): return "[" + items.map {{ describe($0) + "," }}.joined() + "]"
    case .record(let r): return "{{" + r.keys.sorted {{ Array($0.utf8).lexicographicallyPrecedes(Array($1.utf8)) }}.map {{ $0 + ":" + describe(r[$0]!) + "," }}.joined() + "}}"
    }}
}}

func describe(_ expr: Expr) -> String {{
    var out = ""
    for instr in expr.code {{
        switch instr {{
        case .push(let v): out += "push " + describe(v)
        case .slot(let n): out += "slot \\(n)"
        case .local(let n): out += "local \\(n)"
        case .field(let name): out += "field \\(name)"
        case .index: out += "index"
        case .unary(let op): out += "unary \\(op.rawValue)"
        case .binary(let op): out += "binary \\(op.rawValue)"
        case .jump(let t): out += "jump \\(t)"
        case .jumpIfFalse(let t): out += "jumpIfFalse \\(t)"
        case .shortCircuit(let op, let t): out += "shortCircuit \\(op.rawValue) \\(t)"
        case .call(let b, let n): out += "call \\(b.rawValue) \\(n)"
        case .concat(let n): out += "concat \\(n)"
        case .makeList(let n): out += "makeList \\(n)"
        case .makeRecord(let keys): out += "makeRecord " + keys.joined(separator: ",")
        }}
        out += "\\n"
    }}
    return out
}}

let arguments = CommandLine.arguments
guard arguments.count >= 5, let target = Target(rawValue: arguments[1]), let seed = UInt64(arguments[2]), let start = Int(arguments[3]), let count = Int(arguments[4]) else {{ exit(2) }}
let describing = arguments.contains("--describe")
for i in start..<(start + count) {{
    if describing {{
        var rng = LoomFuzzRng(seed: seed, iteration: i)
        var text = ""
        for _ in 0..<16 {{
            let expr = LoomFuzz.randomExpr(&rng)
            let slots = (0..<4).map {{ _ in LoomFuzz.randomValue(&rng, depth: 3) }}
            let locals = (0..<3).map {{ _ in LoomFuzz.randomValue(&rng, depth: 2) }}
            text += describe(expr)
            text += "slots " + slots.map {{ describe($0) + " " }}.joined() + "\\n"
            text += "locals " + locals.map {{ describe($0) + " " }}.joined() + "\\n--\\n"
        }}
        print("\\(i)\\t" + hex(Array(text.utf8)))
    }} else {{
        print("\\(i)\\t" + hex([UInt8](LoomFuzz.input(target, seed: seed, iteration: i))))
    }}
}}
"""


def lines(args, label):
    result = subprocess.run(args, capture_output=True, timeout=600)
    if result.returncode != 0:
        sys.exit(f"{label} failed: {result.stderr.decode(errors='replace')[:2000]}")
    return result.stdout.decode().splitlines()


def builtin_counts(repo):
    expr = (repo / "Sources/LoomCore/Expr.swift").read_text(encoding="utf-8")
    body = between(expr, "public enum Builtin", "    public var isInternal", "builtin")
    swift = sum(len(line.strip()[5:].split(",")) for line in body.splitlines() if line.strip().startswith("case "))
    vm = (repo / "rust/tools/src/fuzz/vm.rs").read_text(encoding="utf-8")
    declared = int(re.search(r"const SWIFT_BUILTINS: usize = (\d+);", vm).group(1))
    return swift, declared


DUMP = """import Foundation
@testable import LoomFuzz
import XCTest

final class ZZRustParity: XCTestCase {
    func testDump() throws {
        let env = ProcessInfo.processInfo.environment
        guard let path = env["LOOM_FUZZ_DUMP"], let jobs = env["LOOM_FUZZ_JOBS"] else { return }
        var out = ""
        for job in jobs.split(separator: ",") {
            let parts = job.split(separator: ":").map(String.init)
            guard let target = LoomFuzz.Target(rawValue: parts[0]), let seed = UInt64(parts[1]), let start = Int(parts[2]), let count = Int(parts[3]) else { continue }
            for i in start..<(start + count) {
                out += "\\(parts[0])\\t\\(seed)\\t\\(i)\\t" + LoomFuzz.input(target, seed: seed, iteration: i).map { String(format: "%02x", $0) }.joined() + "\\n"
            }
        }
        try out.write(toFile: path, atomically: true, encoding: .utf8)
    }
}
"""


def compare_package(rust, repo, scratch, count, only=None):
    targets = ["decoder", *TARGETS, *FILES]
    jobs = [(t, seed, start, count if start == 0 else 20) for t in targets for seed in SEEDS for start in (0, 47790) if not only or t in only]
    if not jobs:
        print("no package comparison jobs")
        return False
    expected = sum(n for _, _, _, n in jobs)
    test = repo / "Tests/LoomFuzzTests/ZZRustParity.swift"
    with tempfile.TemporaryDirectory() as tmp:
        dump = Path(tmp) / "dump.tsv"
        env = dict(os.environ, LOOM_PORTABLE="1", LOOM_FUZZ_DUMP=str(dump), LOOM_FUZZ_JOBS=",".join(f"{t}:{s}:{a}:{n}" for t, s, a, n in jobs))
        test.write_text(DUMP, encoding="utf-8")
        try:
            done = subprocess.run(["swift", "test", "--scratch-path", scratch, "--filter", "ZZRustParity"], cwd=repo, env=env, capture_output=True, timeout=3600)
        finally:
            test.unlink()
        if done.returncode != 0 or not dump.exists():
            sys.exit("swift test failed: " + done.stdout.decode(errors="replace")[-3000:] + done.stderr.decode(errors="replace")[-3000:])
        swift = dump.read_text().splitlines()
    counts_match = len(swift) == expected
    rusty = []
    for t, seed, start, n in jobs:
        reply = lines([rust, "fuzz-input", t, str(seed), str(start), str(n)], "rust")
        if len(reply) != n:
            counts_match = False
            print(f"{t} seed {seed} start {start}: expected {n} Rust lines, got {len(reply)}")
        rusty += [f"{t}\t{seed}\t" + line for line in reply]
    if len(swift) != expected or len(rusty) != expected:
        print(f"expected {expected} lines; {len(swift)} from Swift, {len(rusty)} from Rust")
    differing = sorted({a.split("\t")[0] for a, b in zip(swift, rusty) if a != b})
    if differing:
        print("different inputs for", ", ".join(differing))
        for a, b in [(a, b) for a, b in zip(swift, rusty) if a != b][:6]:
            x, y = a.split("\t"), b.split("\t")
            first = next((i for i in range(min(len(x[3]), len(y[3]))) if x[3][i] != y[3][i]), min(len(x[3]), len(y[3])))
            print(f"  {x[0]} seed {x[1]} iteration {x[2]}: {len(x[3]) // 2} bytes in Swift, {len(y[3]) // 2} in Rust, first difference at byte {first // 2}")
    equal = sum(a == b for a, b in zip(swift, rusty)) if len(swift) == len(rusty) else 0
    print(f"{equal}/{len(rusty)} identical inputs from the real LoomFuzz module ({expected} requested)")
    return counts_match and equal == expected


def compare(swiftc, rust, repo, count):
    swift_cases, declared = builtin_counts(repo)
    print(f"Swift Builtin.allCases: {swift_cases}, SWIFT_BUILTINS in vm.rs: {declared}")
    if swift_cases != declared:
        return False
    total = equal = 0
    with tempfile.TemporaryDirectory() as tmp:
        source = Path(tmp) / "harness.swift"
        binary = Path(tmp) / "harness"
        source.write_text(harness(repo), encoding="utf-8")
        built = subprocess.run([swiftc, "-O", "-o", binary, source], capture_output=True, timeout=1200)
        if built.returncode != 0:
            sys.exit("swiftc failed: " + built.stderr.decode(errors="replace")[:4000])
        jobs = [(t, ["fuzz-input", t]) for t in TARGETS]
        jobs.append(("vm", ["fuzz-input", "vm"]))
        for target, prefix in jobs:
            for describing in ([False, True] if target == "vm" else [False]):
                flags = ["--describe"] if describing else []
                for seed in SEEDS:
                    for start in (0, 47790):
                        n = count if start == 0 else 20
                        a = lines([binary, target, str(seed), str(start), str(n), *flags], "swift")
                        b = lines([rust, "fuzz-input", target, str(seed), str(start), str(n), *flags], "rust")
                        same = sum(x == y for x, y in zip(a, b)) if len(a) == len(b) else 0
                        total += n
                        equal += same
                        if same != n:
                            first = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), None)
                            print(f"{target}{' describe' if describing else ''} seed {seed} start {start}: {same}/{n}, first difference at line {first}")
    print(f"{equal}/{total} identical generated inputs")
    return equal == total


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("rust", help="the Rust loomc")
    p.add_argument("--swiftc", default="swiftc")
    p.add_argument("--repo", type=Path, default=Path(__file__).resolve().parents[3])
    p.add_argument("--count", type=int, default=400, help="iterations per target and seed")
    p.add_argument("--only", help="comma separated targets for the --package comparison")
    p.add_argument("--package", help="a scratch path: also compare with the real LoomFuzz module through `swift test`")
    a = p.parse_args()
    ok = compare(a.swiftc, a.rust, a.repo, a.count)
    if a.package:
        ok = compare_package(a.rust, a.repo, a.package, a.count, a.only.split(",") if a.only else None) and ok
    raise SystemExit(not ok)
