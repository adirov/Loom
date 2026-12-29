import argparse
import os
import re
import subprocess
import sys
from pathlib import Path

SWIFT_BASE = "d6afb6e4e"

SWIFT_DRIVER = r"""#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#elseif canImport(Musl)
import Musl
#elseif canImport(ucrt)
import ucrt
#endif
import Foundation

func readBytes(_ path: String) throws -> [UInt8] {
    Array(try Data(contentsOf: URL(fileURLWithPath: path)))
}

func decodeWord(_ slice: ArraySlice<UInt8>) -> String {
    let prefix: [UInt8] = [0x3D, 0x75, 0x31, 0x36, 0x3A]
    if slice.starts(with: prefix) {
        let rest = String(decoding: slice.dropFirst(prefix.count), as: UTF8.self)
        let units = rest.split(separator: " ").compactMap { UInt16($0, radix: 16) }
        return String(decoding: units, as: UTF16.self)
    }
    return String(decoding: slice, as: UTF8.self)
}

func readWords(_ path: String) throws -> [String] {
    let bytes = try readBytes(path)
    var words: [String] = []
    var start = 0
    for index in bytes.indices where bytes[index] == 0x0A {
        let end = index > start && bytes[index - 1] == 0x0D ? index - 1 : index
        words.append(decodeWord(bytes[start ..< end]))
        start = index + 1
    }
    if start < bytes.count {
        let end = bytes[bytes.count - 1] == 0x0D ? bytes.count - 1 : bytes.count
        words.append(decodeWord(bytes[start ..< end]))
    }
    return words
}

func escape(_ text: String) -> String {
    var result = ""
    result.reserveCapacity(text.count)
    for scalar in text.unicodeScalars {
        switch scalar.value {
        case 0x5C: result.append("\\\\")
        case 0x09: result.append("\\t")
        case 0x0A: result.append("\\n")
        case 0x0D: result.append("\\r")
        default: result.unicodeScalars.append(scalar)
        }
    }
    return result
}

func hexUnit(_ unit: UInt16) -> String {
    let digits = Array("0123456789abcdef")
    return String([
        digits[Int((unit >> 12) & 0xF)],
        digits[Int((unit >> 8) & 0xF)],
        digits[Int((unit >> 4) & 0xF)],
        digits[Int(unit & 0xF)],
    ])
}

func hexUnits(_ text: String) -> String {
    text.utf16.map(hexUnit).joined(separator: ",")
}

func formatWordItem(_ word: LoomSpellingWord) -> String {
    var result = "\(word.range.lowerBound)..\(word.range.upperBound):\(word.script):\(hexUnits(word.text))"
    if !word.parts.isEmpty {
        let parts = word.parts.map { "\($0.range.lowerBound)..\($0.range.upperBound):\(hexUnits($0.text))" }
        result.append("[" + parts.joined(separator: ";") + "]")
    }
    return result
}

func formatSeconds(_ seconds: Double) -> String {
    let micros = max(0, Int64((seconds * 1_000_000.0).rounded()))
    let whole = micros / 1_000_000
    let frac = micros % 1_000_000
    var digits = String(frac)
    while digits.count < 6 { digits = "0" + digits }
    return "\(whole).\(digits)"
}

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(1)
}

let arguments = Array(CommandLine.arguments.dropFirst())
if arguments.first == "--time" {
    guard arguments.count == 5 || arguments.count == 6 else {
        fail("usage: --time <aff> <dic> <accepts-words> <suggest-words> [runs]")
    }
    let runs = arguments.count == 6 ? (Int(arguments[5]) ?? 0) : 5
    guard runs > 0 else { fail("runs must be positive") }
    do {
        var aff = try readBytes(arguments[1])
        var dic = try readBytes(arguments[2])
        let acceptsWords = try readWords(arguments[3])
        let suggestWords = try readWords(arguments[4])
        var dictionary: LoomSpellingDictionary?
        var readTimes: [Double] = []
        var wordCount = 0
        for _ in 0 ..< runs {
            dictionary = nil
            let start = ProcessInfo.processInfo.systemUptime
            let built = LoomSpellingDictionary(affixes: aff, words: dic)
            let elapsed = ProcessInfo.processInfo.systemUptime - start
            guard let built else { fail("invalid dictionary") }
            wordCount = built.wordCount
            dictionary = built
            readTimes.append(elapsed)
        }
        aff = []
        dic = []
        guard let active = dictionary else { fail("missing dictionary") }
        var acceptsTimes: [Double] = []
        var acceptedLast = 0
        var acceptedTotal = 0
        for _ in 0 ..< runs {
            let start = ProcessInfo.processInfo.systemUptime
            var hits = 0
            for word in acceptsWords where active.accepts(word) { hits += 1 }
            acceptsTimes.append(ProcessInfo.processInfo.systemUptime - start)
            acceptedLast = hits
            acceptedTotal += hits
        }
        var suggestTimes: [Double] = []
        var suggestLast = 0
        var suggestTotal = 0
        for _ in 0 ..< runs {
            let start = ProcessInfo.processInfo.systemUptime
            var count = 0
            for word in suggestWords { count += active.suggestions(for: word, limit: 8).count }
            suggestTimes.append(ProcessInfo.processInfo.systemUptime - start)
            suggestLast = count
            suggestTotal += count
        }
        print("read " + readTimes.map(formatSeconds).joined(separator: " "))
        print("accepts " + acceptsTimes.map(formatSeconds).joined(separator: " "))
        print("suggestions " + suggestTimes.map(formatSeconds).joined(separator: " "))
        print("counts \(wordCount) \(acceptedLast) \(suggestLast) \(acceptedTotal) \(suggestTotal)")
    } catch {
        fail("\(error)")
    }
} else if arguments.first == "--accepts-only" {
    guard arguments.count == 4 else { fail("usage: --accepts-only <aff> <dic> <words>") }
    do {
        let aff = try readBytes(arguments[1])
        let dic = try readBytes(arguments[2])
        let words = try readWords(arguments[3])
        if let dictionary = LoomSpellingDictionary(affixes: aff, words: dic) {
            var output = "ok \(dictionary.wordCount)\n"
            output.reserveCapacity(words.count * 2 + 16)
            for word in words {
                output.append(dictionary.accepts(word) ? "1\n" : "0\n")
            }
            print(output, terminator: "")
        } else {
            print("!invalid")
        }
    } catch {
        fail("\(error)")
    }
} else if arguments.first == "--text" {
    guard arguments.count == 2 else { fail("usage: --text <cases>") }
    do {
        let raw = try String(contentsOfFile: arguments[1], encoding: .utf8)
        var output = ""
        for rawLine in raw.split(separator: "\n", omittingEmptySubsequences: false) {
            let line = rawLine.hasSuffix("\r") ? rawLine.dropLast() : rawLine
            if line.isEmpty { continue }
            let fields = line.split(separator: "\t", omittingEmptySubsequences: false)
            if fields[0] == "W" {
                let start = Int(fields[1]) ?? 0
                let end = Int(fields[2]) ?? 0
                let units = fields[3].split(separator: " ").compactMap { UInt16($0, radix: 16) }
                let found = LoomSpellingWord.words(in: units, start ..< end)
                output.append("W")
                for item in found {
                    output.append("\t")
                    output.append(formatWordItem(item))
                }
                output.append("\n")
                let around = LoomSpellingWord.surroundings(of: start ..< end, in: units)
                output.append("S\t\(around.lowerBound)..\(around.upperBound)\n")
                if let done = LoomSpellingWord.finished(in: units) {
                    output.append("F\t\(done.startsSentence ? 1 : 0)\t\(formatWordItem(done.word))\n")
                } else {
                    output.append("F\t-\n")
                }
            } else if fields[0] == "C" {
                let word = decodeWord(Array(fields[1].utf8)[...])
                let startsSentence = fields[2] == "1"
                let found = fields.dropFirst(3).map { decodeWord(Array($0.utf8)[...]) }
                let may = SpellingCorrection.mayChange(word, startsSentence: startsSentence) ? 1 : 0
                let picked = SpellingCorrection.choice(for: word, among: found).map(escape) ?? "-"
                output.append("C\t\(may)\t\(picked)\n")
            }
        }
        print(output, terminator: "")
    } catch {
        fail("\(error)")
    }
} else {
    guard arguments.count == 3 else { fail("usage: <aff> <dic> <words>") }
    do {
        let aff = try readBytes(arguments[0])
        let dic = try readBytes(arguments[1])
        let words = try readWords(arguments[2])
        if let dictionary = LoomSpellingDictionary(affixes: aff, words: dic) {
            var output = "ok \(dictionary.wordCount)\n"
            for word in words {
                output.append(dictionary.accepts(word) ? "1" : "0")
                for suggestion in dictionary.suggestions(for: word, limit: 8) {
                    output.append("\t")
                    output.append(escape(suggestion))
                }
                output.append("\n")
            }
            print(output, terminator: "")
        } else {
            print("!invalid")
        }
    } catch {
        fail("\(error)")
    }
}
"""


def resolve_swift_sources(root: Path, out: Path, explicit: Path | None) -> Path:
    if explicit is not None:
        return explicit.resolve()

    def git(*arguments: str) -> bytes:
        return subprocess.check_output(["git", *arguments], cwd=root)

    folder = "Sources/LoomSpelling"
    names = git("ls-tree", "--name-only", f"{SWIFT_BASE}:{folder}").decode().split()
    sources = out / "swift-before"
    sources.mkdir(parents=True, exist_ok=True)
    for name in names:
        content = git("show", f"{SWIFT_BASE}:{folder}/{name}")
        path = sources / name
        if not path.is_file() or path.read_bytes() != content:
            path.write_bytes(content)
    return sources


def build_programs(crate: Path, root: Path, out: Path, swift_sources: Path) -> tuple[Path, Path]:
    out.mkdir(parents=True, exist_ok=True)
    swiftc = os.environ.get("SWIFTC", "swiftc")
    swift_program = out / ("swift-answers.exe" if os.name == "nt" else "swift-answers")
    swift_inputs = sorted(swift_sources.glob("*.swift"))
    if not swift_inputs:
        raise RuntimeError(f"No Swift source files in {swift_sources}")
    driver = out / "main.swift"
    if not driver.is_file() or driver.read_text(encoding="utf-8") != SWIFT_DRIVER:
        driver.write_text(SWIFT_DRIVER, encoding="utf-8", newline="\n")
    swift_all = [*swift_inputs, driver]
    if not (
        swift_program.is_file()
        and swift_program.stat().st_mtime > max(path.stat().st_mtime for path in swift_all)
    ):
        subprocess.run(
            [
                swiftc,
                "-O",
                "-wmo",
                "-module-cache-path",
                str(out / "modules"),
                *swift_inputs,
                driver,
                "-o",
                swift_program,
            ],
            check=True,
            cwd=out,
        )
    env = dict(os.environ, CARGO_TARGET_DIR=str(out / "target"))
    jobs = os.environ.get("CARGO_BUILD_JOBS", "2")
    subprocess.run(
        [
            "cargo",
            "build",
            "--release",
            "--offline",
            "-j",
            jobs,
            "--manifest-path",
            str(crate / "Cargo.toml"),
            "--example",
            "answers",
        ],
        env=env,
        check=True,
    )
    rust_program = out / "target" / "release" / "examples" / ("answers.exe" if os.name == "nt" else "answers")
    return swift_program, rust_program


def split_lines(data: bytes) -> list[str]:
    text = data.decode("utf-8", errors="replace")
    lines = text.split("\n")
    if lines and lines[-1] == "":
        lines.pop()
    return [line[:-1] if line.endswith("\r") else line for line in lines]


def run_case(program: Path, aff: Path, dic: Path, words: Path) -> list[str]:
    proc = subprocess.run(
        [str(program), str(aff), str(dic), str(words)],
        capture_output=True,
        check=True,
    )
    return split_lines(proc.stdout)


def run_accepts_only(program: Path, aff: Path, dic: Path, words: Path) -> list[str]:
    proc = subprocess.run(
        [str(program), "--accepts-only", str(aff), str(dic), str(words)],
        capture_output=True,
        check=True,
    )
    return split_lines(proc.stdout)


def to_utf16_units(text: str) -> list[int]:
    raw = text.encode("utf-16-le")
    return [int.from_bytes(raw[i:i + 2], "little") for i in range(0, len(raw), 2)]


def make_text_cases(path: Path) -> tuple[int, str]:
    lines: list[str] = []

    def add_text(text: str, start: int | None = None, end: int | None = None) -> None:
        units = to_utf16_units(text)
        lo = 0 if start is None else start
        hi = len(units) if end is None else end
        hex_str = " ".join(f"{u:04x}" for u in units)
        lines.append(f"W\t{lo}\t{hi}\t{hex_str}")

    def add_units(units: list[int], start: int = 0, end: int | None = None) -> None:
        hi = len(units) if end is None else end
        hex_str = " ".join(f"{u:04x}" for u in units)
        lines.append(f"W\t{start}\t{hi}\t{hex_str}")

    def add_corr(word: str, starts: bool, candidates: list[str]) -> None:
        flag = "1" if starts else "0"
        rest = "\t".join(candidates)
        lines.append(f"C\t{word}\t{flag}\t{rest}" if candidates else f"C\t{word}\t{flag}")

    for sample in [
        "",
        " ",
        "hello, (wrold)",
        "don't \u00abкавычки\u00bb שלום",
        "mиx a b2 NASA IMPORTANT",
        "me@example.com ~/one a//b #tag example.com",
        "and/or End.Start",
        "a" * 256,
        "a" * 257,
        "- машина-лапма",
        "hel\u00adlo кто\u2011то по\u2011русски",
        "hello caf\u0065\u0301",
        "мо\u0438\u0306 дом",
        "e\u0302\u0301a",
        "\U0001f44d\U0001f3fd привет",
        "ελληνικά հայերեն العربية हिन्दी বাংলা ਪੰਜਾਬੀ ગુજરાતી தமிழ் తెలుగు ಕನ್ನಡ മലയാളം සිංහල ქართული 한국어",
        "teh",
        "teh ",
        "teh  ",
        "one teh ",
        "one teh\n",
        "One. Teh ",
        "one (teh), ",
        "one \"teh.\" ",
        "said: \u00abteh\u00bb ",
        "Fine!\u201d Teh ",
        "привет мри\u00a0",
        "@teh ",
        "#teh ",
        "/teh ",
        ":teh: ",
        "`teh` ",
        "teh_one ",
        "x=teh ",
        "wrold.com ",
        "https://teh.com ",
        "teh/one ",
        "well-knwon ",
        "v2teh ",
        "TEH ",
        "teh\U0001f44d ",
        "a" * 256 + " ",
        "a" * 300 + " ",
    ]:
        add_text(sample)

    add_text("one two-three, @four five", 6, 6)
    add_text("one two-three, @four five", 3, 4)
    add_text("one two-three, @four five", 4, 20)
    add_text("one two-three, @four five", 90, 99)
    add_text("a" * 1000, 500, 500)

    add_units([0xD800, 0x0061, 0x0062, 0x0020, 0xDC00, 0x0301, 0x0020])
    add_units([0xD800, 0x0061, 0x0062, 0x0020, 0xDC00, 0x0301, 0x0020], 0, 1)
    add_units([0xDC00, 0xD800, 0x0020, 0x0063, 0x0061, 0x0074, 0x0020])
    add_units([0x0063, 0x0061, 0xD800, 0x0074, 0x0020])
    add_units([0xD801, 0xDC00, 0x0020, 0x0064, 0x006F, 0x0067, 0x0020])
    add_units([0x0061, 0x002D, 0xD800, 0x0062, 0x0020])

    for word, starts, cands in [
        ("teh", False, ["tech", "the", "eh"]),
        ("Teh", True, ["the"]),
        ("Teh", False, ["the"]),
        ("TEH", True, ["the"]),
        ("iPone", True, ["iPhone"]),
        ("dont", False, ["don", "don't", "dent"]),
        ("dont", False, ["don\u2019t"]),
        ("dont", False, ["don-t", "don't"]),
        ("paris", False, ["pairs", "Paris"]),
        ("adress", False, ["address", "dress"]),
        ("untill", False, ["until", "untilled"]),
        ("seperate", False, ["separate", "desperate"]),
        ("превет", False, ["привет", "предмет"]),
        ("wich", False, ["which", "witch", "wish"]),
        ("lol", False, ["loll", "lo"]),
        ("infact", False, ["in fact", "infect"]),
        ("infact", False, ["in act", "infect"]),
        ("alot", False, ["a lot", "allot"]),
        ("hte", False, []),
        ("xello", False, ["hello"]),
        ("tommorow", False, ["tomorrow"]),
        ("hello", False, ["hello"]),
        ("acress", False, ["access", "across", "actress"]),
        ("ab", False, ["a'b"]),
        ("abc", False, ["a'bc"]),
        ("ab", False, ["ba"]),
        ("add", False, ["ad"]),
        ("addd", False, ["add"]),
        ("wold", False, ["word"]),
        ("worlx", False, ["world"]),
        ("teh", False, ["the", "the"]),
        ("teh", False, ["the", "The"]),
        ("wellknown", False, ["well-known", "wellknoun"]),
        ("Teh", True, ["teh"]),
        ("", False, ["a"]),
        ("\U00010400ab", False, ["\U00010400ba"]),
        ("=u16:d800 0061 0062", False, ["=u16:d800 0062 0061"]),
    ]:
        add_corr(word, starts, cands)

    path.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    replies = {"W": "WSF", "C": "C"}
    return len(lines), "".join(replies[line[0]] for line in lines)


def valid_text_row(tag: str, line: str) -> bool:
    fields = line.split("\t")
    if fields[0] != tag or not all(fields):
        return False
    if tag == "W":
        return True
    if tag == "S":
        return len(fields) == 2 and re.fullmatch(r"[0-9]+\.\.[0-9]+", fields[1]) is not None
    if tag == "F" and fields[1:] == ["-"]:
        return True
    return len(fields) == 3 and fields[1] in ("0", "1")


def compare_text(swift_program: Path, rust_program: Path, out: Path) -> tuple[bool, int]:
    cases_path = out / "text.cases"
    count, expected = make_text_cases(cases_path)
    swift_lines = split_lines(
        subprocess.run([str(swift_program), "--text", str(cases_path)], capture_output=True, check=True).stdout
    )
    rust_lines = split_lines(
        subprocess.run([str(rust_program), "--text", str(cases_path)], capture_output=True, check=True).stdout
    )
    if len(swift_lines) != len(expected) or len(rust_lines) != len(expected):
        print(
            f"text line count mismatch: expected {len(expected)}, swift={len(swift_lines)} rust={len(rust_lines)}",
            file=sys.stderr,
        )
        return False, count
    for index, (tag, swift_line, rust_line) in enumerate(zip(expected, swift_lines, rust_lines), 1):
        if swift_line != rust_line:
            print(f"text mismatch at line #{index}:", file=sys.stderr)
            print(f"  swift: {swift_line}", file=sys.stderr)
            print(f"  rust:  {rust_line}", file=sys.stderr)
            return False, count
        if not valid_text_row(tag, swift_line):
            print(f"expected {tag} at text line #{index}, got {swift_line!r}", file=sys.stderr)
            return False, count
    return True, count


def make_doubt_cases(out: Path) -> list[tuple[str, Path, Path, Path]]:
    doubts_dir = out / "doubts"
    doubts_dir.mkdir(parents=True, exist_ok=True)
    specs: list[tuple[str, bytes, bytes, list[str]]] = [
        ("doubt_enc_a", b"SET UTF-8\xCC\x81\n", b"1\ncat\n", ["cat"]),
        ("doubt_enc_b", b"SET UTF-8A\xCC\x81\n", b"1\ncat\n", ["cat", "cta"]),
        ("doubt_enc_c", "SET \u0600AUTF-8\n".encode("utf-8"), b"1\ncat\n", ["cat", "cta"]),
        (
            "doubt_cond_dup",
            ("SET UTF-8\nCOMPOUNDMIN 1\nCOMPOUNDFLAG C\nSFX A Y 1\nSFX A 0 a/A [a" + "!" * 1000 + "]\n").encode("utf-8"),
            b"2\nb/AC\na/C\n",
            ["b" + "a" * 20, "ba", "bx"],
        ),
        (
            "doubt_suggest_affix",
            b"SET UTF-8\nTRY esianrtolcdugmphbyfvkwz\nSFX S Y 1\nSFX S 0 s .\n",
            b"2\nplanet/S\nworld\n",
            ["plnets", "plnats", "planets-wrold", "xyzs"],
        ),
        (
            "doubt_suggest_compound",
            b"SET UTF-8\nTRY abcdefghijklmnopqrstuvwxyz\nCOMPOUNDFLAG C\n",
            b"2\nhouse/C\nboat/C\n",
            ["housebaot", "houseboat"],
        ),
        (
            "doubt_suggest_break",
            b"SET UTF-8\nBREAK 1\nBREAK /\n",
            b"2\nhello\nworld\n",
            ["wrold-hello", "hello/hello-wrold", "2026-wrold"],
        ),
        (
            "doubt_suggest_dot_apos",
            b"SET UTF-8\nTRY .\n",
            b"3\nDr.\nd'Arc\nworld\n",
            ["Drx", "Dr.-wrold", "D'ARC-wrold", "2026-wrold"],
        ),
        (
            "doubt_suggest_sharps1",
            "SET UTF-8\nCHECKSHARPS\n".encode("utf-8"),
            "2\ngroß\nworld\n".encode("utf-8"),
            ["GROSS-wrold", "GROSS"],
        ),
        (
            "doubt_suggest_sharps2_forb",
            "SET UTF-8\nCHECKSHARPS\nKEEPCASE K\nFORBIDDENWORD F\nBREAK 1\nBREAK /\n".encode("utf-8"),
            "6\ngroß/K\nHaus/K\nfoo\nbar\nfoo\\/bar/F\nworld\n".encode("utf-8"),
            ["Groß-wrold", "HAUS-wrold", "FOO/BAR", "FOO/BAR-wrold"],
        ),
    ]
    result: list[tuple[str, Path, Path, Path]] = []
    for name, aff, dic, words in specs:
        aff_p = doubts_dir / f"{name}.aff"
        dic_p = doubts_dir / f"{name}.dic"
        words_p = doubts_dir / f"{name}.words"
        aff_p.write_bytes(aff)
        dic_p.write_bytes(dic)
        words_p.write_bytes("".join(f"{w}\n" for w in words).encode("utf-8"))
        result.append((name, aff_p, dic_p, words_p))
    return result


def main() -> int:
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    if hasattr(sys.stderr, "reconfigure"):
        sys.stderr.reconfigure(encoding="utf-8", errors="replace")
    crate = Path(__file__).resolve().parent
    root = crate.parents[1]
    parser = argparse.ArgumentParser(description="Compare Rust and Swift LoomSpelling answers line by line.")
    parser.add_argument("out", type=Path, help="directory for build products")
    parser.add_argument("--fixtures", type=Path, default=crate / "tests" / "fixtures")
    parser.add_argument("--swift-sources", type=Path)
    parser.add_argument("--heavy", action="store_true", help="also compare the generated heavy dictionary sample, 200k accepts, and 200 suggestions")
    parser.add_argument("--case", action="append", dest="cases", help="compare only the named fixture case")
    args = parser.parse_args()

    out = args.out.resolve()
    fixtures = args.fixtures.resolve()
    swift_sources = resolve_swift_sources(root, out, args.swift_sources)
    swift_program, rust_program = build_programs(crate, root, out, swift_sources)

    ok_text, text_cases = compare_text(swift_program, rust_program, out)
    if not ok_text:
        return 1

    selected = set(args.cases) if args.cases else None
    cases: list[tuple[str, Path, Path, Path]] = []
    for aff in sorted(fixtures.glob("*.aff")):
        name = aff.stem
        if selected is not None and name not in selected:
            continue
        dic = aff.with_suffix(".dic")
        words = aff.with_suffix(".words")
        if dic.is_file() and words.is_file():
            cases.append((name, aff, dic, words))

    if selected is None:
        cases.extend(make_doubt_cases(out))

    heavy_dir: Path | None = None
    if args.heavy:
        heavy_dir = out / "heavy"
        if not (
            (heavy_dir / "heavy.aff").is_file()
            and (heavy_dir / "heavy.dic").is_file()
            and (heavy_dir / "heavy.words").is_file()
            and (heavy_dir / "heavy.accepts.words").is_file()
            and (heavy_dir / "heavy.suggest.words").is_file()
        ):
            subprocess.run(
                [sys.executable, str(crate / "make-fixtures.py"), "--heavy-only", "--out", str(heavy_dir)],
                check=True,
            )
        cases.append((
            "heavy",
            heavy_dir / "heavy.aff",
            heavy_dir / "heavy.dic",
            heavy_dir / "heavy.words",
        ))
        cases.append((
            "heavy.suggest",
            heavy_dir / "heavy.aff",
            heavy_dir / "heavy.dic",
            heavy_dir / "heavy.suggest.words",
        ))

    if not cases:
        raise RuntimeError(f"No fixture cases found in {fixtures}")

    total_words = 0
    accepted = 0
    rejected = 0
    suggestions = 0
    invalid_dicts = 0

    for name, aff, dic, words_path in cases:
        raw_words = split_lines(words_path.read_bytes())
        swift_lines = run_case(swift_program, aff, dic, words_path)
        rust_lines = run_case(rust_program, aff, dic, words_path)

        if not swift_lines or not rust_lines or swift_lines[0] != rust_lines[0]:
            print(f"mismatch in {name} header ({aff.name}, {dic.name}):", file=sys.stderr)
            print(f"  swift: {swift_lines[0] if swift_lines else '<empty>'}", file=sys.stderr)
            print(f"  rust:  {rust_lines[0] if rust_lines else '<empty>'}", file=sys.stderr)
            return 1

        if swift_lines[0] == "!invalid":
            if len(swift_lines) != 1 or len(rust_lines) != 1:
                print(
                    f"invalid dictionary reply count in {name}: expected 1, swift={len(swift_lines)}, rust={len(rust_lines)}",
                    file=sys.stderr,
                )
                return 1
            invalid_dicts += 1
            continue

        expected_lines = 1 + len(raw_words)
        if len(swift_lines) != expected_lines or len(rust_lines) != expected_lines:
            print(
                f"line count mismatch in {name}: expected {expected_lines}, swift={len(swift_lines)}, rust={len(rust_lines)}",
                file=sys.stderr,
            )
            return 1

        for index, (word, swift_line, rust_line) in enumerate(zip(raw_words, swift_lines[1:], rust_lines[1:])):
            if swift_line != rust_line:
                print(f"mismatch in {name} at word #{index + 1} ({word!r}):", file=sys.stderr)
                print(f"  swift: {swift_line}", file=sys.stderr)
                print(f"  rust:  {rust_line}", file=sys.stderr)
                return 1
            total_words += 1
            if swift_line.startswith("1"):
                accepted += 1
            else:
                rejected += 1
            suggestions += swift_line.count("\t")

    if heavy_dir is not None:
        aff = heavy_dir / "heavy.aff"
        dic = heavy_dir / "heavy.dic"
        accepts_path = heavy_dir / "heavy.accepts.words"
        raw_words = split_lines(accepts_path.read_bytes())
        swift_lines = run_accepts_only(swift_program, aff, dic, accepts_path)
        rust_lines = run_accepts_only(rust_program, aff, dic, accepts_path)
        if not swift_lines or not rust_lines or swift_lines[0] != rust_lines[0]:
            print("mismatch in heavy.accepts header", file=sys.stderr)
            return 1
        expected_lines = 1 + len(raw_words)
        if len(swift_lines) != expected_lines or len(rust_lines) != expected_lines:
            print(
                f"line count mismatch in heavy.accepts: expected {expected_lines}, swift={len(swift_lines)}, rust={len(rust_lines)}",
                file=sys.stderr,
            )
            return 1
        for index, (word, swift_line, rust_line) in enumerate(zip(raw_words, swift_lines[1:], rust_lines[1:])):
            if swift_line != rust_line:
                print(f"mismatch in heavy.accepts at word #{index + 1} ({word!r}):", file=sys.stderr)
                print(f"  swift: {swift_line}", file=sys.stderr)
                print(f"  rust:  {rust_line}", file=sys.stderr)
                return 1
            total_words += 1
            if swift_line == "1":
                accepted += 1
            else:
                rejected += 1

    print(
        f"{len(cases)} dictionary runs ({invalid_dicts} invalid), {text_cases} text/correction cases, "
        f"{total_words} words, {accepted} accepted, {rejected} rejected, {suggestions} suggestions, zero differences"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
