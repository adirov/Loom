#!/usr/bin/env python3
"""Byte-for-byte proof for the Rust theme export (rust/tools/src/theme_export.rs).

The same cases run through the real Swift file (Sources/LoomTools/Portable/ThemeExport.swift,
cut to its pure parts and built with swiftc) and through rust/tools/examples/theme_export.rs.
The script compares stdout and every file each side writes (themes.json and images/).

Usage: python3 rust/tools/proof/theme_export.py --work <empty scratch directory>
"""

import argparse
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
THEME_SWIFT = ROOT / "Sources/LoomTools/Portable/ThemeExport.swift"
STYLE_SWIFT = ROOT / "Sources/LoomCore/Style.swift"
# Shared reader turns integer-valued numbers into Int (so -0.0 and 1e+17 lose their Foundation form),
# and the shared key sorter does not place non-ASCII keys as Foundation does on Linux.
KNOWN_GAPS = {"gap_numbers", "gap_non_ascii_key_order", "gap_non_ascii_image_name"}
# On macOS Foundation stores a non-ASCII image name decomposed (NFD); Rust writes the name as given (NFC).

DRIVER = r'''
import Foundation

var requests: [String] = []

func number(_ value: Any?) -> CGFloat {
    CGFloat((value as? NSNumber)?.doubleValue ?? .nan)
}

func dump(_ raw: [String: Any]) -> String {
    guard let decoded = LoomThemeArtifact.decode(raw) else { return "nil" }
    let colors = decoded.colors.keys.sorted().map { key -> String in
        let (rgb, alpha) = decoded.colors[key]!
        return "\(key)=" + String(format: "%06x", rgb) + ":\(Int((alpha * 255).rounded()))"
    }
    let fonts = decoded.fonts.map { table in
        table.keys.sorted().map { key -> String in
            let (size, weight) = table[key]!
            return "\(key)=" + String(format: "%016llx", Double(size).bitPattern) + ":" + weight
        }
    } ?? ["none"]
    return "colors[\(colors.joined(separator: " "))] fonts[\(fonts.joined(separator: " "))] dark=\(decoded.isDark)"
}

let arguments = CommandLine.arguments
let cases = try! JSONSerialization.jsonObject(with: Data(contentsOf: URL(fileURLWithPath: arguments[1]))) as! [[String: Any]]
let outRoot = URL(fileURLWithPath: arguments[2], isDirectory: true)
var report = ""
for theCase in cases {
    let name = theCase["name"] as! String
    report += "case \(name)\n"
    for point in (theCase["hex"] as? [[Any]]) ?? [] {
        report += "hex \(LoomThemeArtifact.hex(point.map { number($0) }) ?? "nil")\n"
    }
    for raw in (theCase["decode"] as? [[String: Any]]) ?? [] {
        report += "decode \(dump(raw))\n"
    }
    if let ordering = theCase["ordering"] as? [String: Any] {
        report += "ordering \(LoomThemeArtifact.orderedPayloads(ordering).map { $0.name }.joined(separator: ","))\n"
    }
    let themes = ((theCase["themes"] as? [[String: Any]]) ?? []).map {
        (name: $0["name"] as! String, payload: $0["payload"] as! [String: Any])
    }
    let images = (theCase["images"] as? [String]) ?? []
    let directory = outRoot.appendingPathComponent(name, isDirectory: true)
    try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    let table = theCase["png"] as? [String: String]
    let png: ((String) -> Data?)? = table.map { table in
        { (image: String) -> Data? in
            requests.append(image)
            return table[image].map { Data($0.utf8) }
        }
    }
    requests = []
    LoomThemeArtifact.export(themes, to: directory, imageNames: images, png: png)
    report += "requests1 \(requests.joined(separator: ","))\n"
    requests = []
    LoomThemeArtifact.export(themes, to: directory, imageNames: images, png: png)
    report += "requests2 \(requests.joined(separator: ","))\n"
    report += "images \(LoomThemeArtifact.exportedImageNames(in: directory).joined(separator: ","))\n"
    var found: [String] = []
    if let data = try? Data(contentsOf: directory.appendingPathComponent("themes.json")),
       let json = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] {
        found = LoomThemeArtifact.orderedPayloads(json).filter { LoomThemeArtifact.decode($0.payload) != nil }.map { $0.name }
    }
    report += "themes-in \(found.joined(separator: ","))\n"
}
print(report, terminator: "")
'''


def swift_cut(work):
    """Pure parts of ThemeExport.swift plus the hex parser from Style.swift."""
    source = THEME_SWIFT.read_text()
    head, marker, _ = source.partition("    static func themes(in directory")
    if not marker:
        sys.exit("ThemeExport.swift layout changed: themes(in:) not found")
    lines = [line for line in head.splitlines() if not line.startswith("import Loom")]
    theme = "\n".join(lines) + "\n}\n"
    style = STYLE_SWIFT.read_text()
    start = style.index("    public static func hexRGBA")
    end = style.index("    private static func isClear")
    color = "enum ColorRef {\n" + style[start:end] + "}\n"
    directory = work / "swift"
    directory.mkdir(parents=True, exist_ok=True)
    (directory / "ThemeCut.swift").write_text(theme)
    (directory / "ColorRefCut.swift").write_text(color)
    (directory / "main.swift").write_text(DRIVER)
    binary = directory / "theme_export_swift"
    subprocess.run(
        ["swiftc", "-O", "-o", str(binary), str(directory / "ThemeCut.swift"),
         str(directory / "ColorRefCut.swift"), str(directory / "main.swift")],
        check=True,
    )
    return binary


def theme(name, colors, fonts, dark):
    return {"name": name, "payload": {"colors": colors, "fonts": fonts, "isDark": dark}}


def cases():
    light = {"text": "#000000", "accent": "#33669980", "path/x": "#abcdef"}
    dark = {"text": "#ffffff"}
    return [
        {
            "name": "basic",
            "themes": [theme("light", light, {"body": [13.5, "medium"]}, False), theme("dark", dark, {}, True)],
            "images": ["z-icon", "a-icon"],
            "png": {"z-icon": "z", "a-icon": "a"},
            "decode": [{"colors": light, "fonts": {"body": [13.5, "medium"]}, "isDark": False}],
        },
        {
            "name": "key_order_and_numbers",
            "themes": [
                theme("theme10", {"buffers": "#010101", "bufferViews": "#020202", "Zeta": "#030303", "alpha": "#040404", "item10": "#050505", "item2": "#060606", "_x": "#070707", "B": "#080808"},
                      {"buffers": [1e300, "bold"], "bufferViews": [1e-07, "regular"], "x": [100.0, "regular"], "y": [0.1, "medium"], "w": [123456789.125, "thin"], "v": [1e15, "x"]}, False),
                theme("Theme2", {}, {}, False),
                theme("alpha", {}, {}, True),
                theme("Beta", {}, {}, False),
                theme("theme2", {}, {}, False),
            ],
            "images": [],
        },
        {
            "name": "escapes",
            "themes": [theme("tab/x", {"a/b": "#010203", "q\"uote": "#040506", "back\\slash": "#070809"}, {}, False),
                       theme("tab", {"s": "tab\there\u0001ctrl\u2028 \u00e9"}, {}, False)],
            "images": ["icon-e"],
            "png": {"icon-e": "e"},
        },
        {
            "name": "gap_numbers",
            "themes": [theme("numbers", {}, {"z": [-0.0, "light"], "v": [1e17, "x"]}, False)],
        },
        {
            "name": "gap_non_ascii_key_order",
            "themes": [theme("\u00e9/\u00fc", {}, {}, False), theme("tab", {}, {}, False)],
        },
        {
            "name": "gap_non_ascii_image_name",
            "themes": [],
            "images": ["icon-\u00e9"],
            "png": {"icon-\u00e9": "e"},
        },
        {
            "name": "ordering_fallback",
            "ordering": {"light": {"colors": {"text": "#000000"}}, "dark": {"colors": {"text": "#ffffff"}}, "junk": 1},
        },
        {
            "name": "ordering_explicit",
            "ordering": {"light": {"colors": {"text": "#000000"}}, "dark": {"colors": {"text": "#ffffff"}},
                         "order": ["light", "missing", "dark", "light"]},
        },
        {
            "name": "malformed_decode",
            "decode": [
                {"fonts": {}},
                {"colors": {"bad": 1}},
                {"colors": {"valid": "#00112200", "missingHash": "001122", "badDigit": "#xx0022", "short": "#123"},
                 "fonts": {"good": [14, "regular"], "wrongWeight": [14, 2], "wrongSize": ["14", "regular"], "wrongCount": [13]}},
                {"colors": {}, "fonts": {"belowMinimum": [0.5, "regular"], "aboveMaximum": [900, "regular"]}},
                {"colors": {}},
                {"colors": {}, "fonts": {}},
                {"colors": {"t": "#ffffff"}, "fonts": {"flag": [True, "bold"], "bad": "x"}, "isDark": True},
                {"colors": {"t": "#ffffff"}, "fonts": {"bad": "x"}},
            ],
        },
        {
            "name": "hex",
            "hex": [[1, 0, 0.5], [0.2, 0.4, 0.6, 0.5], [1, 0], [0.5, 0.5, 0.5], [1.5, 0, 0], [0.999, 0, 0], [0.25, 0.5, 0.75, 1]],
        },
        {
            "name": "missing_png_provider",
            "themes": [theme("empty", {}, {}, False)],
            "images": ["missing"],
        },
        {
            "name": "empty_export",
            "themes": [],
            "images": [],
            "png": {},
        },
    ]


def tree(path):
    return {p.relative_to(path).as_posix(): p.read_bytes() for p in sorted(path.rglob("*")) if p.is_file()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work", type=Path, required=True, help="empty scratch directory")
    args = parser.parse_args()
    work = args.work.resolve()
    work.mkdir(parents=True, exist_ok=True)
    cases_file = work / "cases.json"
    cases_file.write_text(json.dumps(cases(), indent=1))

    swift = swift_cut(work)
    swift_out = work / "swift-out"
    swift_run = subprocess.run([str(swift), str(cases_file), str(swift_out)], capture_output=True, text=True, check=True)

    rust_out = work / "rust-out"
    rust_run = subprocess.run(
        ["cargo", "run", "-q", "--manifest-path", str(ROOT / "rust/Cargo.toml"), "-p", "loom-tools",
         "--example", "theme_export", "--", str(cases_file), str(rust_out)],
        capture_output=True, text=True, check=True,
    )

    def strict_lines(text):
        kept, case = [], ""
        for line in text.splitlines():
            if line.startswith("case "):
                case = line[5:]
            if case not in KNOWN_GAPS:
                kept.append(line)
        return kept

    stdout_same = strict_lines(swift_run.stdout) == strict_lines(rust_run.stdout)
    gap_stdout_same = swift_run.stdout == rust_run.stdout
    swift_files = tree(swift_out)
    rust_files = tree(rust_out)
    # Gap cases are known differences in the shared JSON reader and key sorter, reported apart.
    gap = lambda name: name.split("/")[0] in KNOWN_GAPS
    differing = sorted(
        name for name in set(swift_files) | set(rust_files)
        if swift_files.get(name) != rust_files.get(name) and not gap(name)
    )
    gap_differing = sorted(
        name for name in set(swift_files) | set(rust_files)
        if swift_files.get(name) != rust_files.get(name) and gap(name)
    )
    json_files = [name for name in swift_files if name.endswith("themes.json")]
    image_files = [name for name in swift_files if name.endswith(".png")]
    for name in differing:
        print("differs:", name)
    for name in gap_differing:
        print("known gap still differs:", name)
    strict = [n for n in swift_files if not gap(n)]
    print(f"cases {len(cases())} (known gaps {len(KNOWN_GAPS)})")
    print(f"stdout lines {len(strict_lines(swift_run.stdout))} identical {stdout_same} (gap cases identical {gap_stdout_same})")
    print(f"files {len(strict)} strict identical {not differing}")
    print(f"themes.json bytes {sum(len(swift_files[n]) for n in json_files if not gap(n))}")
    print(f"png bytes {sum(len(swift_files[n]) for n in image_files if not gap(n))}")
    ok = stdout_same and not differing
    print("PASS" if ok else "FAIL")
    if not ok:
        sys.stdout.write(swift_run.stdout + "---\n" + rust_run.stdout)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
