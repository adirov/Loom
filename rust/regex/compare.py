import argparse
import concurrent.futures
import os
import random
import re
import statistics
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
from bench_time import measure_bytes

parser = argparse.ArgumentParser(description="Compare the Rust and Swift regular expressions, or time both with --time.")
parser.add_argument("out", type=Path, help="directory for build products and the Swift reference driver")
parser.add_argument("--cases", type=int, default=60000, help="number of random patterns")
parser.add_argument("--seed", type=int, default=360)
parser.add_argument("--time", action="store_true")
parser.add_argument("--swift", default="855bf720a", help="commit that still has the Swift version")
parser.add_argument("--only", choices=["swift", "rust"], help="with --time: one side")
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
crate = Path(__file__).resolve().parent
tests = crate.parents[1] / "Tests"
suffix = ".exe" if os.name == "nt" else ""
reference = out / "main.swift"
reference.write_text(encoding="utf-8", data=r"""import Foundation

func bytes(_ hex: Substring) -> [UInt8] {
    let digits = Array(hex.utf8).map { $0 < 58 ? $0 - 48 : $0 - 87 }
    return stride(from: 0, to: digits.count, by: 2).map { digits[$0] << 4 | digits[$0 + 1] }
}
func hex(_ text: String) -> String {
    let digits = Array("0123456789abcdef".utf8)
    return String(decoding: text.utf8.flatMap { [digits[Int($0 >> 4)], digits[Int($0 & 15)]] }, as: UTF8.self)
}
struct Case {
    let mode: Substring, pattern: String, text: String, limit: Int, group: Int
    init(_ line: String) {
        let parts = line.split(separator: " ", omittingEmptySubsequences: false)
        mode = parts[0]
        pattern = String(decoding: bytes(parts[1]), as: UTF8.self)
        text = String(decoding: bytes(parts[2]), as: UTF8.self)
        limit = Int(parts[3])!
        group = Int(parts[4])!
    }
    func answer(_ cache: LoomRegex.ProgramCache?) -> String {
        switch mode {
        case "m": return LoomRegex.matches(text, pattern: pattern, cache: cache).map { $0 ? "1" : "0" } ?? "-"
        case "e": return LoomRegex.extract(text, pattern: pattern, group: group, cache: cache).map { "=" + hex($0) } ?? "-"
        case "f": return LoomRegex.findAll(text, pattern: pattern, limit: limit, group: group, cache: cache).map { $0.map { "=" + hex($0) }.joined() + "." } ?? "-"
        case "t": return LoomRegex.filter(pattern).map { "\($0.admits(inputBytes: text.utf8.count)) \(LoomRegex.matches(text, program: $0))" } ?? "-"
        case "c": return "\(LoomRegex.evaluationCost(inputBytes: limit, pattern: pattern))"
        default: return LoomRegex.problem(in: pattern).map { "=" + hex($0) } ?? "-"
        }
    }
    func work(_ cache: LoomRegex.ProgramCache?, _ filter: LoomRegex.Program?) -> Int {
        switch mode {
        case "m": return LoomRegex.matches(text, pattern: pattern, cache: cache) == true ? 1 : 0
        case "e": return LoomRegex.extract(text, pattern: pattern, group: group, cache: cache)?.utf8.count ?? 0
        case "f": return LoomRegex.findAll(text, pattern: pattern, limit: limit, group: group, cache: cache)?.count ?? 0
        case "t": return LoomRegex.matches(text, program: filter!) ? 1 : 0
        case "c": return LoomRegex.evaluationCost(inputBytes: limit, pattern: pattern)
        default: return LoomRegex.problem(in: pattern)?.utf8.count ?? 0
        }
    }
}
let mode = CommandLine.arguments.dropFirst().first
if mode == "keep" {
    let pattern = readLine()!
    let caches = (0..<20000).map { _ in LoomRegex.ProgramCache() }
    for cache in caches { _ = LoomRegex.extract("", pattern: pattern, cache: cache) }
    print(caches.count)
} else if mode == "unknown" {
    for value in 0..<UInt32(0x110000) {
        if let scalar = Unicode.Scalar(value), scalar.properties.generalCategory == .unassigned { print(value) }
    }
} else if mode == "time" {
    while let line = readLine() {
        let one = Case(line), cache = line.hasSuffix(" new") ? nil : LoomRegex.ProgramCache()
        let filter = one.mode == "t" ? LoomRegex.filter(one.pattern) : nil
        var total = 0, count = 1, samples: [Double] = []
        func run(_ count: Int) -> Double {
            let start = DispatchTime.now().uptimeNanoseconds
            for _ in 0..<count { total &+= one.work(cache, filter) }
            return Double(DispatchTime.now().uptimeNanoseconds - start)
        }
        while run(count) < 2_000_000 { count *= 2 }
        for _ in 0..<5 { samples.append(run(count) / Double(count)) }
        print(total == .min ? "" : samples.map { "\($0)" }.joined(separator: " "))
    }
} else {
    let cache = LoomRegex.ProgramCache()
    while let line = readLine() {
        let one = Case(line)
        print(one.answer(line.hasSuffix(" kept") ? cache : nil))
    }
}
""")
env = dict(os.environ, CARGO_TARGET_DIR=str(out / "target"))
swift_program = out / ("swift-reference" + suffix)
rust_program = out / "target" / "release" / "examples" / ("compare" + suffix)
if args.only != "rust":
    for name in ("LoomRegex.swift", "RegexProblem.swift"):
        shown = subprocess.run(["git", "show", f"{args.swift}:Sources/LoomCore/{name}"], cwd=crate.parents[1], check=True, capture_output=True)
        (out / name).write_bytes(shown.stdout)
    subprocess.run([os.environ.get("SWIFTC", "swiftc"), "-O", "-wmo", "-package-name", "loom", "-module-cache-path", str(out / "modules"),
                    out / "LoomRegex.swift", out / "RegexProblem.swift", reference, "-o", swift_program], check=True, cwd=out)
if args.only != "swift":
    subprocess.run(["cargo", "build", "--release", "--offline", "-j", "6", "--manifest-path", crate / "Cargo.toml", "--example", "compare"],
                   env=env, check=True)
programs = [p for p, name in ((swift_program, "rust"), (rust_program, "swift")) if args.only != name]


def line(mode, pattern, text="", limit=32, group=0, cache="new"):
    return f"{mode} {pattern.encode().hex()} {text.encode().hex()} {limit} {group} {cache}\n"


def ask(program, lines, *arguments):
    answers = subprocess.run([program, *arguments], input="".join(lines), text=True, capture_output=True, check=True).stdout.splitlines()
    if len(answers) != len(lines):
        raise RuntimeError(f"{program} stopped after {len(answers)} of {len(lines)} lines")
    return answers


KEPT_PATTERNS = 20000


def peak(program, mode, text):
    args = [mode] if mode else []
    output, _, _, rss = measure_bytes(program, *args, stream=text.encode())
    if mode == "keep" and output.strip() != str(KEPT_PATTERNS).encode():
        raise RuntimeError(f"{program} did not keep {KEPT_PATTERNS:,} patterns")
    if not mode and len(output.splitlines()) != len(text.splitlines()):
        raise RuntimeError(f"{program} returned the wrong number of results")
    return rss


chat = "plain chat message without links 42 "
russian = "Привет, это обычное сообщение без ссылок, 42 слова подряд. "
links = "see https://example.com/a?b=1#c and http://t.me/loom_dev then "
trim = r"[\p{L}\p{M}\p{N}]((.|\n|\r)*[\p{L}\p{M}\p{N}])?"
mail = r"[A-Z0-9a-z._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z][A-Za-z]"
if args.time:
    heavy = {
        "trim 1,300 bytes of English, extract": line("e", trim, (chat * 40)[:1290] + " ", cache="kept"),
        "trim 1,300 bytes of Russian, extract": line("e", trim, (russian * 20)[:700], cache="kept"),
        "words of 4,000 bytes of Russian, find 64": line("f", r"\p{L}+", (russian * 60)[:2200], 64, cache="kept"),
        "words of 4,000 bytes of English, find 64": line("f", r"\w+", (chat * 120)[:4000], 64, cache="kept"),
        "links in 1,500 bytes, find 64": line("f", r"https?://[A-Za-z0-9._~:/?#=&%-]+", (links * 30)[:1500], 64, cache="kept"),
        "no link in 1,500 bytes, matches": line("m", r"https?://[A-Za-z0-9._~:/?#=&%-]+", (chat * 50)[:1500], cache="kept"),
        "word before a digit, 4,000 letters, matches": line("m", "[a-z]+[0-9]", "abcdefghij" * 400, cache="kept"),
        "mail address, 1,200 bytes with @ signs, matches": line("m", mail, ("some.name@ and other@host then " * 40)[:1200], cache="kept"),
        "mail address, 1,200 bytes with @ signs, find": line("f", mail, ("some.name@ and other@host then " * 40)[:1200], cache="kept"),
        "no mail address, 60 bytes, find": line("f", mail, (chat * 2)[:60], cache="kept"),
        "no mail address, 1,200 bytes, find": line("f", mail, (chat * 40)[:1200], cache="kept"),
        "no @ sign, 4,000 bytes of Russian, find": line("f", "(.+)@(.+)", (russian * 60)[:2200], cache="kept"),
        "one of four Russian words, 1,500 bytes, matches": line("m", "(один|два|три|четыре)[0-9]?", (russian * 20)[:820], cache="kept"),
        "one of four words, 1,700 bytes, matches": line("m", r"(alpha|beta|gamma|delta)[0-9]{2}", ("gamma delta alphabet x9 " * 100)[:1700], cache="kept"),
        "bounded word of a list, 2,000 bytes, matches": line("m", r"\b(cat|dog|bird)\b", ("category dogma birdie scatter " * 80)[:2000], cache="kept"),
        "two texts between brackets, 1,800 bytes, find": line("f", r"\{\{([a-z]+)\}\}|\[([a-z]+)\]", ("Hi {{name}}, see [this] now " * 90)[:1800], 64, 2, cache="kept"),
        "empty loop (a|b*)*c, 2,000 bytes, extract": line("e", "(a|b*)*c", "ab" * 1000 + "c", cache="kept"),
        "72 steps, 400 bytes, matches": line("m", "a?" * 36 + "a" * 36 + "b", "a" * 400, cache="kept"),
        "digits only, 4,000 bytes, input filter": line("t", "[0-9]", "0123456789" * 400),
        "letters only, 2,000 Russian letters, input filter": line("t", r"[\p{L}]", "приветмир" * 222),
        "short: ^[0-9]+$ on 5 bytes, matches": line("m", "^[0-9]+$", "12345", cache="kept"),
        "short: colour on 7 bytes, matches": line("m", "^#[0-9A-F]{6}$", "#12ABEF", cache="kept"),
        "short: code in 9 bytes, extract": line("e", "[0-9]{4}", "code 0042", cache="kept"),
        "short: trim 13 bytes, extract": line("e", trim, "  two words  ", cache="kept"),
        "short, pattern not kept: ^[0-9]+$, matches": line("m", "^[0-9]+$", "12345"),
        "short, pattern not kept: mail address, matches": line("m", mail, "name@example.com"),
        "cost of a pattern with a count": line("c", "^#[0-9A-F]{6}$", limit=7),
        "problem of a 120 byte pattern": line("p", "([a-z]+[0-9]?|x)" * 7 + "(?=a)"),
    }
    cases = list(heavy.values())
    if len(programs) == 2 and ask(programs[0], cases) != ask(programs[1], cases):
        raise SystemExit("the results differ")
    samples = [[[] for _ in cases] for _ in programs]
    for _ in range(5):
        for side, program in zip(samples, programs):
            for values, times in zip(side, ask(program, cases, "time")):
                values.extend(map(float, times.split()))
    for index, name in enumerate(heavy):
        values = [(min(side[index]) / 1000, statistics.median(side[index]) / 1000) for side in samples]
        text = " | ".join(f"{least:.3f} | {middle:.3f}" for least, middle in values)
        print(f"| {name} | {text} |" + (f" {values[0][1] / values[1][1]:.1f}x |" if len(values) == 2 else ""))
    if os.name != "nt":
        for name, mode, text in (("memory of one kept pattern: ^[0-9]+$", "keep", "^[0-9]+$\n"), ("memory of one kept pattern: trim", "keep", trim + "\n"),
                                 ("memory of one kept pattern: mail address", "keep", mail + "\n"), ("empty loop: peak of the process", "", heavy["empty loop (a|b*)*c, 2,000 bytes, extract"])):
            sizes = [(peak(program, mode, text) - peak(program, "", "")) / (KEPT_PATTERNS if mode else 1) for program in programs]
            values = " | ".join(f"{size:,.0f} bytes" if size > 0 else "not measurable" for size in sizes)
            ratio = f" {sizes[0] / sizes[1]:.1f}x |" if len(sizes) == 2 and min(sizes) > 0 else " not measurable |"
            print(f"| {name} | {values} |{ratio}")
    raise SystemExit

rng = random.Random(args.seed)


def literals(source):
    raw = re.findall(r'#"(.*?)"#', source)
    plain = re.findall(r'(?<!#)"((?:[^"\\\n]|\\.)*)"', re.sub(r'#".*?"#', "", source))
    escapes = {"n": "\n", "r": "\r", "t": "\t", "0": "\0"}
    unicode = lambda text: re.sub(r"\\u\{([0-9A-Fa-f]+)\}", lambda found: chr(int(found[1], 16)), text)
    return raw + [re.sub(r"\\(.)", lambda found: escapes.get(found[1], found[1]), unicode(text)) for text in plain]


def written():
    files = sorted((tests / "LoomTests").glob("*Regex*.swift"))
    files += [path for path in sorted((crate.parents[1] / "docs").rglob("*.md")) if re.search(r"\b(matches|extract|findAll)\(", path.read_text(encoding="utf-8"))]
    for path in files:
        texts = sorted(set(literals(path.read_text(encoding="utf-8"))))
        short = [text for text in texts if len(text.encode()) <= 200]
        for pattern in texts:
            yield line("p", pattern)
            yield line("c", pattern, limit=rng.randrange(5000))
            for text in short:
                yield line("m", pattern, text)
                yield line("t", pattern, text)
                yield line("f", pattern, text, 64, rng.randrange(4))


single = ["a", "b", "c", "x", "1", "_", "-", "@", " ", "é", "Ж", "ß", "ё", "中", "😀", "\u0301", "\u200d", "٣", "²", "\n", "\r"]
classes = [r"\d", r"\w", r"\s", r"\D", r"\W", r"\S", r"\p{L}", r"\p{M}", r"\p{N}", r"\P{L}", r"\P{M}", r"\P{N}", ".", r"\.", r"\\", r"\n", r"\t", r"\r", r"\-", r"\$",
           "[ab]", "[^a]", "[a-c]", "[^a-c]", "[0-9A-F]", "[a]", r"[\d_]", r"[^\s]", r"[\p{L}\d]", r"[^\p{L}]", r"[\p{M}\p{N}-]", "[а-я]", "[^Ж]", "[a-]", "[-a]", "[é-ё]", r"[\]a]", "[😀-😎]", r"[\w@.]"]
wild = [chr(low + index) for low in (0x20, 0xA0, 0x300, 0x400, 0x600, 0x900, 0xE00, 0x1100, 0x2000, 0x3040, 0x4E00, 0xAC00, 0xFE00, 0x1D400, 0x1F300, 0xE0100) for index in range(0, 96, 7)]


def pattern(depth=0):
    kind = rng.random()
    if depth > 3 or kind < 0.42:
        return rng.choice(single if rng.random() < 0.55 else classes)
    if kind < 0.5:
        return rng.choice(["^", "$", r"\b", r"\B"])
    if kind < 0.68:
        body = "(" + "|".join(pattern(depth + 1) if rng.random() < 0.9 else "" for _ in range(rng.randint(1, 3))) + ")"
    elif kind < 0.86:
        return "".join(pattern(depth + 1) for _ in range(rng.randint(2, 4)))
    else:
        body = rng.choice(single[:9] if rng.random() < 0.55 else classes)
    low, high = sorted((rng.randrange(4), rng.randrange(5)))
    return body + rng.choice(["*", "+", "?", "", f"{{{low}}}", f"{{{low},}}", f"{{{low},{high}}}"])


def damaged(text):
    at = rng.randrange(len(text) + 1)
    return text[:at] + rng.choice(["(", ")", "[", "]", "{", "}", "?", "*", "+", "\\", "-", "|", "{2", "{9,2}", "(?", r"\q", r"\p{Z}", ""]) + text[at + rng.randrange(2):]


def text(length):
    letters = rng.choice([single, single[:4], ["a", "b"], ["a", "b", "c", "1", " "], single + wild])
    if rng.random() < 0.2:
        return "".join(rng.sample(single + wild, min(length, len(single))))
    return "".join(rng.choice(letters) for _ in range(length))


def generated(count):
    for index in range(count):
        source = pattern()
        if index % 5 == 0:
            source = damaged(source)
        cache = rng.choice(["new", "kept"])
        yield line("p", source)
        yield line("c", source, limit=rng.choice([0, 7, 511, 1023, 4096, 4097]))
        for length in (rng.randrange(6), rng.randrange(24), rng.choice([12, 40, 90, 200])):
            sample = text(length)
            yield line("m", source, sample, cache=cache)
            yield line("e", source, sample, group=rng.choice([0, 0, 1, 2, 3, 8, 9, -1]), cache=cache)
            yield line("f", source, sample, rng.choice([-1, 0, 1, 2, 5, 64, 99]), rng.randrange(4), cache)
        yield line("t", source, text(rng.randrange(12)))


def heavy():
    sources = ["(a|b*)*c", "(a*)*b", "(a|a)*b", "a*a*a*b", "(a?){20}a{20}", "a*b|a", "(a*b)|a", "(.*)x|.", "(a|ab)(c|bcd)(d*)", ".*.*=", "(a*)+$", r"(\w+\s?)+$", "([a-z]+)*[0-9]",
               r"[a-z]{1,30}[0-9]", r"\w+@\w+", r"(\p{L}+\s)*x", "(^|b)a", "(a|b|ab)*c", "((a*)*)*b", "(a+)(b+)?", "a{0,60}b", "[ab]{2,40}c|b", "(b|a*)(c|a)", "x*", "()", "(a|)*c", r"\b", "$", "^"]
    for source in sources + [trim, mail] + [pattern() for _ in range(300)]:
        most = 65536 // (len(source.encode()) + 1) - 1
        for size in (most, most + 1, 4096, 4097, most // 2, most // 5):
            size = max(0, min(size, 4097))
            for part in ("a", "ab", "aab ", "aЖ", chat, russian, "a1", "x=", "some.name@ "):
                sample = (part * size).encode()[:size].decode(errors="ignore")
                yield line("m", source, sample)
                yield line("f", source, sample, rng.choice([1, 2, 64]), rng.randrange(3))


def long():
    for _ in range(args.cases // 20):
        source = pattern() + rng.choice(["", "", "#", "1x", "$", r"\b@"])
        for _ in range(6):
            sample = text(rng.randrange(250, 1500)) + rng.choice(["", "aB1@", text(9)])
            yield line("m", source, sample, cache="kept")
            yield line("t", source, sample[:rng.randrange(400)])


def groups():
    for source in ("[a-z]+(@)[a-z]+", "[a-z]+(@)([a-z]*)", "([a-z]+)@[a-z]*", "[a-z]+(@[a-z])", "([a-z]*@)[0-9]?$"):
        for sample in ("ab@cd @ ef@gh", "@", "a@", "@b", "aЖ@b1", "ab@cd " * 40 + "x@7"):
            for group in range(4):
                yield line("e", source, sample, group=group)
                yield line("f", source, sample, 64, group)


def needed():
    words = ["@", "[0-9]", "#", "[.!]", "x", "[^é]", "Ж", "[а-я]"]
    letters = ["слово", "ёж", "é", "ß", "中文", "知らせ", "😀", "[а-я]", "[é-ё]", "[😀-😎]", r"\p{N}", "[^a]", "zoo", "x1"]
    for _ in range(args.cases // 30):
        source = rng.choice(["", "", "^", r"\b"]) + rng.choice(["(.+)", "(.*)", r"(\w|\s)+", r"(\p{L}+\s)*", "(a|b*)*", pattern()])
        source += rng.choice(words) + rng.choice(["", "", "+", "?", "{2}", "{0,2}"]) + rng.choice(["", "(.+)", pattern()])
        if rng.random() < 0.5:
            source = "(" + "|".join(rng.sample(letters, rng.randint(1, 5))) + ")" + rng.choice(["", "+", "x", r"\b"])
        for _ in range(4):
            filler = rng.choice(["a", "Привет, мир ", "é", "知らせが届き", "plain chat ", "😀😎", text(12)])
            sample = (filler * 400)[:rng.choice([5, 20, 23, 24, 25, 62, 64, 66, 130, 400])]
            at = rng.randrange(len(sample) + 1)
            sample = sample[:at] + rng.choice(["", "@", "7", "#", "x", "Ж", "слово", "中文", text(3)]) + sample[at:]
            group, cache = rng.randrange(3), rng.choice(["new", "kept"])
            yield line("m", source, sample, cache=cache)
            yield line("e", source, sample, group=group, cache=cache)
            yield line("f", source, sample, rng.choice([1, 3, 64]), group, cache)
    for source in ("([\0-Ж]*x中)|[\0-Ж]", "([\0-Ж]a?)+中|a", "([\0-Ж]*)*中x|[\0-Ж]", "^" * 128, "b+a$"):
        for sample in ("ba", "bab", "é" * 150, "中" * 200 + "ab" * 300, "中😀" * 150 + "b" * 600, "中a" * 400):
            sample = sample.encode()[:65536 // (len(source.encode()) + 1) - 1].decode(errors="ignore")
            for mode in "mef":
                yield line(mode, source, sample, 64)


def loops():
    sources = ["(b?)*" * 6 + "()+" * 20 + "c|a", "(b?)*" * 5 + "(b?)+" * 10 + "c|a"]
    for _ in range(200):
        source, length = "", rng.randrange(12, 112)
        while len(source) < length:
            source += rng.choice(["()", "(a?)", "(b?)", "(b*)", "(|a)", r"(\b)", "(a|b?)", "(b?c?)", "((b?)+)"]) + rng.choice(["+", "+", "*", "{1,}", "{2,}"])
        sources.append(source + rng.choice(["c|a", "(c|a)", "c", ""]))
    for source in sources:
        most = 65536 // (len(source) + 1) - 1
        for size in (most, most * 3 // 4, most // 2, 414, 696):
            for part in ("a", "ab", "aЖ"):
                sample = (part * size).encode()[:size].decode(errors="ignore")
                yield line("f", source, sample, 64, rng.randrange(3))


def limits():
    for source in ("a" * 128, "a" * 129, "é" * 64, "é" * 65, "a{126}", "a{127}", "a{128}", "a{129}", "(a{10}){12}", "(a{10}){13}", "a{0}", "a{0,0}", "a{,2}", "a{2,1}", "a{99999999999999999999}",
                   "(" * 16 + "a" + ")" * 16, "(" * 17 + "a" + ")" * 17, "(a)" * 8, "(a)" * 9, "(a)" * 10, "[" + "ab" * 63 + "]", "a?" * 64, "a*" * 64, "(a*)*" * 25, "()*" * 42, "a**", "a|" * 64, "", "|", "()", "[]", "[^]", "[]a]", "a{1}{2}", r"\b*", "^*", "\\"):
        for sample in ("", "a", "a" * 8, "a" * 63, "a" * 64, "a" * 65, "a" * 128, "a" * 507, "a" * 508, "a" * 4096, "a" * 4097, "é" * 2048, "é" * 2049, "\u0301" * 9):
            yield line("p", source)
            yield line("c", source, limit=len(sample))
            yield line("m", source, sample)
            yield line("t", source, sample)
            for group in (-1, 0, 1, 2, 7, 8, 9):
                yield line("e", source, sample, group=group)
                yield line("f", source, sample, rng.choice([-9, 0, 1, 63, 64, 65, 9999]), group)


def categories():
    for name in ("L", "M", "N"):
        for start in range(0, 0x110000, 64):
            yield line("f", rf"\p{{{name}}}+", "".join(chr(code) for code in range(start, start + 64) if not 0xD800 <= code < 0xE000), 64)


def newer(cases):
    unknown = set(map(int, subprocess.run([swift_program, "unknown"], capture_output=True, text=True, check=True).stdout.split()))
    singles = [(ord(sample), line("f", pattern, sample)) for pattern, text in cases for sample in text]
    answers = [ask(program, [case for _, case in singles]) for program in programs]
    wrong = {code for index, (code, _) in enumerate(singles) if answers[0][index] != answers[1][index]}
    return wrong & unknown, wrong - unknown


def show(case, answers):
    mode, source, sample, limit, group, cache = case.rstrip("\n").split(" ")
    sample = bytes.fromhex(sample).decode()
    print(f"{mode} pattern {bytes.fromhex(source).decode()!a} text {sample[:120]!a} ({len(sample)}) limit {limit} group {group} {cache}: {answers[0][:200]} | {answers[1][:200]}", file=sys.stderr)


failures = 0
with concurrent.futures.ThreadPoolExecutor(4) as pool:
    for name, cases in (("written", written()), ("limits", limits()), ("random", generated(args.cases)), ("heavy", heavy()), ("groups", groups()), ("needed", needed()), ("loops", loops()), ("long", long()), ("categories", categories())):
        cases = list(cases)
        parts = [cases[at:at + 2000] for at in range(0, len(cases), 2000)]
        answers = [[answer for part in pool.map(lambda part: ask(program, part), parts) for answer in part] for program in programs]
        wrong = [index for index in range(len(cases)) if answers[0][index] != answers[1][index]]
        if name == "categories" and wrong:
            spans = [case.split(" ")[1:3] for case in (cases[index] for index in wrong)]
            left_out, other = newer([[bytes.fromhex(field).decode() for field in span] for span in spans])
            print(f"left out: {len(left_out):,} characters that this system's Unicode table does not have yet")
            wrong = wrong if other else []
        for index in wrong[:20]:
            show(cases[index], [side[index] for side in answers])
        found = sum(answer not in ("-", "0", ".", "=") and not answer.endswith("false") for answer in answers[0])
        print(f"{name}: {len(cases):,} cases, {found:,} with a result, {len(wrong)} differences")
        failures += len(wrong)
raise SystemExit(1 if failures else 0)
