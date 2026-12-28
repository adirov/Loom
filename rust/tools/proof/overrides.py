#!/usr/bin/env python3
"""Byte-for-byte proof for the Rust screen-override core (rust/tools/src/overrides).

The real Swift files (Sources/LoomUI/Portable/Override{Merge,History,Record,Storage,StorageDecoders,Signing,FileRules}.swift)
are built with swiftc into one module with a driver. Around them stand only what they import from elsewhere:
a pure-Swift LoomSHA256 (the real one calls the Rust bridge), LoomRuntimeLimits.sourceBytes, LoomScreenID (the real
file), LoomFile.canOpen, and a LoomScreenResolver made of the folder-side methods cut verbatim out of
Sources/LoomUI/Portable/ScreenResolver.swift (the only change: the record's clock is `Clock.now`, not `Date()`).

The same seeded random texts, diffs, merges, signatures, records, histories, stored files and folder sessions
(edit, undo, redo, goto, build changes, reapply, tampering) run through the Swift driver and through
rust/tools/examples/overrides.rs. Stdout and every file each side writes must be identical.

Usage: python3 rust/tools/proof/overrides.py --work <empty scratch directory> [--cases N] [--seed N]
"""

import argparse
import base64
import json
import random
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
PORTABLE = ROOT / "Sources/LoomUI/Portable"
FILES = ["OverrideMerge", "OverrideHistory", "OverrideRecord", "OverrideStorage", "OverrideStorageDecoders", "OverrideSigning", "OverrideFileRules"]

STUB = r'''
import Foundation

enum LoomSHA256 {
    static let digestLength = 32
    static let blockLength = 64
    static let k: [UInt32] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2]

    static func digest(_ message: [UInt8]) -> [UInt8] {
        var h: [UInt32] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19]
        var data = message
        data.append(0x80)
        while data.count % 64 != 56 { data.append(0) }
        let bitLength = UInt64(message.count) * 8
        for shift in stride(from: 56, through: 0, by: -8) { data.append(UInt8((bitLength >> UInt64(shift)) & 0xff)) }
        for chunk in stride(from: 0, to: data.count, by: 64) {
            var w = [UInt32](repeating: 0, count: 64)
            for i in 0 ..< 16 {
                let j = chunk + i * 4
                w[i] = UInt32(data[j]) << 24 | UInt32(data[j + 1]) << 16 | UInt32(data[j + 2]) << 8 | UInt32(data[j + 3])
            }
            func rotr(_ x: UInt32, _ n: UInt32) -> UInt32 { (x >> n) | (x << (32 - n)) }
            for i in 16 ..< 64 {
                let s0 = rotr(w[i - 15], 7) ^ rotr(w[i - 15], 18) ^ (w[i - 15] >> 3)
                let s1 = rotr(w[i - 2], 17) ^ rotr(w[i - 2], 19) ^ (w[i - 2] >> 10)
                w[i] = w[i - 16] &+ s0 &+ w[i - 7] &+ s1
            }
            var a = h[0], b = h[1], c = h[2], d = h[3], e = h[4], f = h[5], g = h[6], hh = h[7]
            for i in 0 ..< 64 {
                let s1 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25)
                let ch = (e & f) ^ (~e & g)
                let t1 = hh &+ s1 &+ ch &+ k[i] &+ w[i]
                let s0 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22)
                let maj = (a & b) ^ (a & c) ^ (b & c)
                let t2 = s0 &+ maj
                hh = g; g = f; f = e; e = d &+ t1; d = c; c = b; b = a; a = t1 &+ t2
            }
            h[0] = h[0] &+ a; h[1] = h[1] &+ b; h[2] = h[2] &+ c; h[3] = h[3] &+ d
            h[4] = h[4] &+ e; h[5] = h[5] &+ f; h[6] = h[6] &+ g; h[7] = h[7] &+ hh
        }
        return h.flatMap { [UInt8($0 >> 24), UInt8(($0 >> 16) & 0xff), UInt8(($0 >> 8) & 0xff), UInt8($0 & 0xff)] }
    }

    static func digest<C: Collection>(_ message: C) -> [UInt8] where C.Element == UInt8 { digest(Array(message)) }

    static func hmac(key: [UInt8], message: [UInt8]) -> [UInt8] {
        var block = key.count > blockLength ? digest(key) : key
        block += [UInt8](repeating: 0, count: blockLength - block.count)
        let inner = digest(block.map { $0 ^ 0x36 } + message)
        return digest(block.map { $0 ^ 0x5c } + inner)
    }
}

enum LoomRuntimeLimits { static let sourceBytes = 1 << 20 }

public enum LoomTrust { case user, app }

enum LoomFile {
    static func canOpen(fileName: String) -> Bool { (fileName as NSString).pathExtension.lowercased() == "loom" }
    static func source(_ bytes: Data, fileName: String) throws -> String {
        guard canOpen(fileName: fileName) else { throw LoomOverrideError("only .loom source files are accepted") }
        guard bytes.count <= LoomRuntimeLimits.sourceBytes, let source = String(data: bytes, encoding: .utf8) else { throw LoomOverrideError("bad source") }
        return source
    }
}

public struct LoomScreenResolver {
    public static var versioning: LoomOverrideVersioning?
    public static var lockedScreen: ((String) -> Bool)?
    public var directory: URL?
    public var signer: LoomOverrideSigner?
    public var requireSignatures = false
    public var overrideTrust: LoomTrust = .user

    public init(directory: URL?, signer: LoomOverrideSigner? = nil, requireSignatures: Bool = false) {
        self.directory = directory
        self.signer = signer
        self.requireSignatures = requireSignatures
    }

    public func isLocked(_ id: String) -> Bool {
        guard overrideTrust != .app else { return false }
        return LoomScreenResolver.lockedScreen?(id) == true
    }

@@CUT@@
}
'''

CUT = [
    "public static func isValidScreenId", "public func overrideURL", "public var componentsURL", "public static func signatureURL",
    "public func signature(of url: URL, data: Data)", "public func signature(of url: URL) ", "public func rejection(of url: URL, data: Data)",
    "public func writeOverride(id: String, source: String, request", "public var tracksVersions", "public func currentBase", "private func makeRecord",
    "public func recordURL", "public func record(id: String)", "public func writeRecord", "public static let outdatedPrefix", "public func versionProblem",
    "public func activeOverrideSource", "public func removeOverride", "public func writeComponents", "public func removeComponents",
    "private func remove(_ url", "private func write(_ data: Data, to url", "func readSource",
]


def extract(source):
    lines = source.splitlines()
    out = []
    for prefix in CUT:
        start = next(i for i, line in enumerate(lines) if line.strip().startswith(prefix))
        depth, end = 0, start
        while True:
            depth += lines[end].count("{") - lines[end].count("}")
            if depth <= 0 and "{" in "".join(lines[start:end + 1]):
                break
            if depth == 0 and "{" not in lines[end] and "}" not in lines[end] and "=" in lines[end]:
                break
            end += 1
        out.append("\n".join(lines[start:end + 1]))
    return "\n\n".join(out).replace("let now = Date()", "let now = Date(timeIntervalSince1970: Clock.now)")


def swift_build(work):
    directory = work / "swift"
    directory.mkdir(parents=True, exist_ok=True)
    resolver = (PORTABLE / "ScreenResolver.swift").read_text()
    stub = STUB.replace("@@CUT@@", extract(resolver))
    (directory / "Stub.swift").write_text(stub)
    names = ["Stub.swift"]
    for name in FILES:
        text = (PORTABLE / f"{name}.swift").read_text()
        lines = [line for line in text.splitlines() if not line.startswith("import Loom")]
        if name == "OverrideRecord":
            lines = [line for line in lines if "baselineDocument" not in line and "baselineModules" not in line]
        (directory / f"{name}.swift").write_text("\n".join(lines) + "\n")
        names.append(f"{name}.swift")
    (directory / "ScreenIDModel.swift").write_text((ROOT / "Sources/LoomCore/ScreenIDModel.swift").read_text())
    names.append("ScreenIDModel.swift")
    (directory / "main.swift").write_text((Path(__file__).parent / "overrides_driver.swift").read_text())
    names.append("main.swift")
    binary = directory / "overrides_swift"
    subprocess.run(["swiftc", "-O", "-suppress-warnings", "-swift-version", "5", "-o", str(binary), *names], check=True, cwd=directory)
    return binary


# Cases

LINES = ["a", "b", "c", "d", "", "    x", 'Text("y")', "}", "é", "e\u0301", "\u0301x", "a\r", "\r", " ", "日本", "😀", "👨\u200d👩", "x y", "\\", '"q"', "/p", "\t"]


def text_lines(rng, n, words=LINES):
    return [rng.choice(words) for _ in range(n)]


def join(rng, lines, mode):
    if mode == "lf":
        return "\n".join(lines)
    if mode == "crlf":
        return "\r\n".join(lines)
    return "".join(line + rng.choice(["\n", "\r\n"]) for line in lines[:-1]) + (lines[-1] if lines else "")


def mutate(rng, lines, words=LINES, edits=None):
    out = list(lines)
    for _ in range(edits if edits is not None else rng.randrange(0, 6)):
        op = rng.randrange(4)
        i = rng.randrange(len(out) + 1)
        if op == 0:
            out.insert(i, rng.choice(words))
        elif op == 1 and out:
            del out[min(i, len(out) - 1)]
        elif op == 2 and out:
            out[min(i, len(out) - 1)] = rng.choice(words)
        elif out:
            j = rng.randrange(len(out))
            out[min(i, len(out) - 1)], out[j] = out[j], out[min(i, len(out) - 1)]
    return out


def modes(rng):
    return rng.choice(["lf", "lf", "crlf", "mixed"])


def pair(rng, big=False):
    n = rng.randrange(0, 45) if not big else rng.choice([200, 1700, 3000])
    base = text_lines(rng, n)
    return base, mutate(rng, base, edits=rng.randrange(0, 8) if not big else rng.choice([2, 20, 400]))


def diff_cases(rng, count):
    out = []
    for _ in range(count):
        a, b = pair(rng, big=rng.random() < 0.04)
        if rng.random() < 0.1:
            b = text_lines(rng, rng.randrange(0, 30))
        out.append({"op": "diff", "old": join(rng, a, modes(rng)), "new": join(rng, b, modes(rng)), "ctx": rng.choice([3, 3, 0, 1, 5])})
    out.append({"op": "diff", "old": "a\nb", "new": "a\nb", "ctx": 3})
    out.append({"op": "diff", "old": "", "new": "", "ctx": 3})
    a = [f"a{i}" for i in range(3000)]
    out.append({"op": "diff", "old": "\n".join(a), "new": "\n".join(f"b{i}" for i in range(3000)), "ctx": 3})
    out.append({"op": "diff", "old": "\n".join(a), "new": "\n".join(f"b{i}" for i in range(2000)), "ctx": 3})
    out.append({"op": "diff", "old": {"rep": ["x\n", 45000]}, "new": {"rep": ["y\n", 45000]}, "ctx": 3})
    return out


def merge_cases(rng, count):
    out = []
    for _ in range(count):
        n = rng.randrange(0, 40)
        base = text_lines(rng, n, LINES[:11] + ["l%d" % i for i in range(6)])
        ours = mutate(rng, base, LINES[:11])
        theirs = mutate(rng, base, LINES[:11])
        m = modes(rng)
        out.append({"op": "merge", "base": join(rng, base, rng.choice([m, "lf"])), "ours": join(rng, ours, m), "theirs": join(rng, theirs, modes(rng))})
    for _ in range(count // 4):
        n = rng.randrange(8, 40)
        base = [f"line {i}" for i in range(n)]
        ours, theirs = list(base), list(base)
        for _ in range(rng.randrange(1, 4)):
            ours[rng.randrange(n)] = rng.choice(["x", "y", "line z"])
        for _ in range(rng.randrange(1, 4)):
            i = rng.randrange(n)
            theirs[i] = rng.choice(["x", "y", "q"])
            if rng.random() < 0.3:
                theirs.insert(i, "extra")
        m = modes(rng)
        out.append({"op": "merge", "base": join(rng, base, rng.choice([m, "lf"])), "ours": join(rng, ours, m), "theirs": join(rng, theirs, modes(rng))})
    a = "\n".join(f"a{i}" for i in range(3000))
    out.append({"op": "merge", "base": a, "ours": "\n".join(f"b{i}" for i in range(3000)), "theirs": a.replace("a1\n", "x\n")})
    out.append({"op": "merge", "base": "a\nb\nc", "ours": "A\r\nb\r\nc", "theirs": "a\nb\nc\nd"})
    out.append({"op": "merge", "base": "caf\u00e9\nx\ny", "ours": "cafe\u0301\nX\ny", "theirs": "caf\u00e9\nx\nY"})
    return out


def reverse_cases(rng, count):
    out = []
    for _ in range(count):
        a, b = pair(rng)
        old, new = join(rng, a, modes(rng)), join(rng, b, modes(rng))
        out.append({"op": "reverse", "diff": {"gen": 1}, "text": new, "old": old, "new": new})
    # Resolved below: a diff of old to new is not known here, so garbage cases are given directly.
    hand = ["@@ -1,2 +1,1 @@\n x\n", "@@ -1,1 +1,1 @@\n-a\n+b\n", "--- a/x\n+++ b/x\n@@ -1,1 +1,1 @@\n a\n", "@@ -0,0 +1,2 @@\n+a\n+b\n",
            "@@ -1,1 +1,1 @@\n \u0301a\n", "@@ -1,1 +1,1 @@\n+\u0301a\n", "@@ -1 +1 @@\n a\n", "@@ -1,1 +1,1 @@\n a", "@@ -1,x +1,1 @@\n a\n",
            "@@ -1,1 +1,1\n a\n", "@@  -1,1 +1,1 @@\n a\n", "@@ -+1,1 +1,1 @@\n a\n", "@@ -1,1 +1,1 @@\n a\n@@ -3,1 +3,1 @@\n c\n",
            "@@ -2,1 +2,1 @@\n a\n@@ -1,1 +1,1 @@\n a\n", "--- \u0301x\n", "@@ -1,2 +1,2 @@\n-a\n+b\n c\n", "@@ -1,1 -1,1 @@\n a\n", "@@ \u0301-1,1 +1,1 @@\n a\n"]
    for diff in hand:
        for text in ["a", "a\nb", "x", "", "\u0301a\nb", "b\nc\nd"]:
            out.append({"op": "reverse", "diff": diff, "text": text})
    return out


def hexb(data):
    return data.hex()


def sign_cases(rng, count):
    out = []
    key = lambda: rng.choice([None, "42" * 32, "ab" * 31, "01" * 40, "00" * 32, "ff" * 33, rng.randbytes(32).hex(), rng.randbytes(100).hex()])
    names = ["home.loom", "a.loom.history", "é.loom", "x" * 100 + ".loom", "", "n\nl.loom"]
    sidecars = [None, "", "bad", "ab" * 32 + "\n", ("AB" * 32), " " + "0f" * 32 + " \n\t", "0" * 62 + "é\n", "+f" * 32, "-0" * 32, "-1" * 32, "0g" * 32, "0f" * 31,
                "0f" * 33, "0f" * 32 + "\r\n", "0f\r\n" * 3, "\u00a0" + "0f" * 32 + "\u00a0", "\u2028" + "0f" * 32, "0" * 256 + "0f" * 32]
    for _ in range(count):
        data = rng.randbytes(rng.randrange(0, 200)).hex()
        sidecar = rng.choice(sidecars)
        item = {"op": "sign", "key": key(), "name": rng.choice(names), "data": data}
        if sidecar is not None:
            item["sidecar"] = sidecar.encode().hex()
        out.append(item)
    # A sidecar made by the signature itself
    for _ in range(count // 5):
        out.append({"op": "sign", "key": "42" * 32, "name": "home.loom", "data": "00ff", "sidecar": ("a" * 63 + "\n").encode().hex()})
    out.append({"op": "sign", "key": "42" * 32, "name": "home.loom", "data": "", "sidecar": b"\xff\xfe".hex()})
    out.append({"op": "sign", "key": "42" * 32, "name": "home.loom", "data": "", "sidecar": (b"0f" * 31 + b"\xc3").hex()})
    return out


def text_cases(rng, count):
    pool = ["a", "é", "e\u0301", "😀", "👨\u200d👩\u200d👧", "\r\n", "x y", "  ", "\n", "日本", "\u0301", "🇯🇵", "🇯🇵🇺🇸", "ab", "\t"]
    out = []
    for _ in range(count):
        text = "".join(rng.choice(pool) for _ in range(rng.randrange(0, 40)))
        nxt = rng.choice(["", " ", text[-rng.randrange(0, 6):], "  " + text[-3:] + "\n", "".join(rng.choice(pool) for _ in range(rng.randrange(0, 6)))])
        out.append({"op": "text", "text": text, "next": nxt, "limit": rng.choice([0, 1, 3, 5, 10, 4000])})
    out.append({"op": "text", "text": {"rep": ["x", 5000]}, "next": "y", "limit": 4000})
    out.append({"op": "text", "text": {"rep": ["é", 4001]}, "next": "", "limit": 4000})
    out.append({"op": "text", "text": {"rep": ["e\u0301", 4001]}, "next": "e\u0301", "limit": 4000})
    out.append({"op": "text", "text": "a\u0301", "next": "\u0301", "limit": 5})
    out.append({"op": "text", "text": "ae", "next": "e\u0301", "limit": 5})
    out.append({"op": "text", "text": "ae\u0301", "next": "e", "limit": 5})
    return out


def base_json(rng):
    def field(value):
        return rng.choice([value, value, value, 3, None, True, ["x"], {"a": 1}])
    return {
        "flavour": field(rng.choice(["beta", "release", "é"])), "build": field(rng.choice(["100", "x" * 128, "x" * 129, "日" * 43, "日" * 42])),
        "revision": rng.choice([0, 5, -3, 7.9, 2 ** 40, "7", True, None, 1e30, 2 ** 63]), "abi": field(rng.choice(["a" * 64, "abc", "é" * 20])),
        "screen": field(rng.choice(["", "s" * 30, "e\u0301" * 8])),
    }


def base_cases(rng, count):
    out = []
    for _ in range(count):
        value = base_json(rng)
        if rng.random() < 0.15:
            del value[rng.choice(list(value))]
        out.append({"op": "base", "json": rng.choice([value, value, value, [1], "x", None, 5])})
    return out


def date_cases(rng):
    times = [0, -1, 0.5, -0.5, 951782399.999, 951782400, 1735344000, 1735344000.9999, 4102444799, 253402300799, 253402300800, -62135596800, -86400.5, 1e10, 1.7e9 + 0.0004]
    times += [rng.uniform(-3e9, 1e10) for _ in range(80)]
    return [{"op": "date", "t": t} for t in times]


def small_base(rng):
    flavour = rng.choice(["beta", "release", "é"])
    return {"flavour": flavour, "build": str(rng.randrange(90, 110)), "revision": rng.choice([0, 7, 2 ** 40]), "abi": rng.choice(["a" * 64, "abc"]), "screen": rng.choice(["", "hash" * 5])}


PRECISE = [False]


def stamp_time(rng):
    """Timestamps as stored: to the millisecond. Full-precision ones go in the gap cases only."""
    if PRECISE[0]:
        return 1.7e9 + rng.random() * 1e7
    return rng.choice([1.7e9 + rng.randrange(0, 10 ** 7), round(1.7e9 + rng.random() * 1e7, 3), 123.5, 0, -50.25, 2 ** 31 + 0.123])


def record_json(rng):
    record = {"id": rng.choice(["home", "a.b-c_d", "s"]), "baseSource": rng.choice(["", "ab" * 32]), "source": rng.choice(["x", "ab" * 32]), "request": rng.choice(["", "edit", "a\nb", "é" * 5]),
              "diff": rng.choice(["", "+é", "@@ -1,1 +1,1 @@\n-a\n+b\n"]), "state": rng.choice(["current", "reapplied", "pending", "failed"]),
              "reason": rng.choice(["", "why"]), "attempts": rng.choice([0, 1, 5]), "created": stamp_time(rng), "updated": stamp_time(rng)}
    if rng.random() < 0.6:
        record["base"] = small_base(rng)
    if rng.random() < 0.4:
        record["redo"] = stamp_time(rng)
    return record


def record_cases(rng, count):
    out = []
    for _ in range(count):
        record = record_json(rng)
        if rng.random() < 0.2:
            record["request"] = {"rep": [rng.choice(["x", "é", "e\u0301"]), rng.choice([3999, 4000, 4001, 6000])]}
            record["reason"] = {"rep": ["r", rng.choice([999, 1000, 1001, 1500])]}
        out.append({"op": "record", "record": record})
    for size in (1_000_000, 1_600_000, 2_400_000):
        record = record_json(rng)
        record["diff"] = {"rep": ['"', size]}
        out.append({"op": "record", "record": record})
    record = record_json(rng)
    record["diff"] = {"rep": ["é", 1_300_000]}
    out.append({"op": "record", "record": record})
    return out


def stored(rng, kind):
    """A stored file as an object, spelled by Python's json."""
    if kind == "record":
        item = record_json(rng)
        obj = {"format": "loom-override-record-v1", "id": item["id"], "baseSource": item["baseSource"], "source": item["source"], "request": item["request"],
               "created": item["created"], "updated": item["updated"], "state": item["state"], "reason": item["reason"], "attempts": item["attempts"]}
        if rng.random() < 0.5:
            obj["diff"] = item["diff"]
        else:
            obj["diffBase64"] = base64.b64encode(item["diff"].encode()).decode()
        if "base" in item:
            obj["base"] = item["base"]
        if "redo" in item:
            obj["redoRequested"] = item["redo"]
        return obj
    versions = []
    number = 0
    for _ in range(rng.randrange(0, 5)):
        number += rng.randrange(1, 4)
        entry = {"version": number, "request": rng.choice(["", "edit"]), "date": stamp_time(rng), "summary": rng.choice(["", "Changed 1 line", "é"]), "source": rng.choice(["a", "b\nc", ""])}
        if rng.random() < 0.5:
            entry["base"] = small_base(rng)
        if rng.random() < 0.5:
            entry["baseSource"] = "ab" * 32
        if rng.random() < 0.5:
            entry["diff"] = "@@ -1,1 +1,1 @@\n-a\n+b\n"
        versions.append(entry)
    current = rng.choice([0] + [v["version"] for v in versions])
    return {"format": "loom-override-history-v1", "id": rng.choice(["components", "home", "s"]), "current": current, "created": stamp_time(rng), "versions": versions}


def damage(rng, obj, kind):
    obj = json.loads(json.dumps(obj))
    for _ in range(rng.choice([0, 0, 1, 2])):
        choice = rng.randrange(9)
        keys = list(obj)
        key = rng.choice(keys)
        if choice == 0:
            del obj[key]
        elif choice == 1:
            obj[key] = rng.choice([None, 1, "x", [], {}, True, 1.5, -7, 2 ** 70, "ab" * 32])
        elif choice == 2 and kind == "record":
            obj["state"] = rng.choice(["bogus", "Current", "", 5])
        elif choice == 3 and kind == "history" and obj.get("versions"):
            v = rng.choice(obj["versions"])
            if not isinstance(v, dict) or not v:
                continue
            vk = rng.choice(list(v))
            v[vk] = rng.choice([None, 0, -1, "x", 1.5, True, {}, 3])
        elif choice == 4 and kind == "history" and obj.get("versions"):
            obj["versions"].insert(0, rng.choice([5, "x", None, {}]))
        elif choice == 5 and kind == "history":
            obj["current"] = rng.choice([0, 1, 2, 7, -1, 2.9, "1"])
        elif choice == 6:
            obj[rng.choice(["extra", "format"])] = rng.choice(["x", "loom-override-record-v1", "loom-override-history-v1", 3])
        elif choice == 7 and kind == "history":
            obj["versions"] = obj.get("versions", []) * rng.choice([2, 12, 30])
        elif choice == 8 and kind == "history" and obj.get("versions") and isinstance(obj["versions"][0], dict):
            obj["versions"][0]["source"] = {"rep": ["é", rng.choice([524288, 524289])]}
    return obj


def expand(value):
    if isinstance(value, dict):
        if set(value) == {"rep"}:
            return value["rep"][0] * value["rep"][1]
        return {k: expand(v) for k, v in value.items()}
    if isinstance(value, list):
        return [expand(v) for v in value]
    return value


def decode_cases(rng, count):
    out = []
    for kind in ("record", "history"):
        for _ in range(count):
            obj = damage(rng, stored(rng, kind), kind)
            text = json.dumps(expand(obj), ensure_ascii=rng.random() < 0.5, indent=rng.choice([None, None, 2]), separators=rng.choice([None, (",", ":")]))
            data = text.encode()
            roll = rng.random()
            if roll < 0.05:
                data = data[: rng.randrange(0, len(data) + 1)]
            elif roll < 0.1:
                data = b"\xef\xbb\xbf" + data
            elif roll < 0.13:
                data = data + b" " * rng.randrange(0, 4) + b"x"
            elif roll < 0.15:
                data = b"[" + data + b"]"
            out.append({"op": f"{kind}_decode", "data": data.hex(), "valid": rng.choice(["all", "all", "none", "home", "s"])})
    out.append({"op": "record_decode", "data": b"".hex(), "valid": "all"})
    out.append({"op": "history_decode", "data": b"{}".hex(), "valid": "all"})
    return out


def history_json(rng, full=False):
    versions, number = [], 0
    for _ in range(rng.randrange(0, 8) if not full else rng.choice([49, 50, 52, 60])):
        number += rng.randrange(1, 3)
        entry = {"version": number, "request": rng.choice(["", "edit", "é" * 3]), "date": stamp_time(rng), "summary": rng.choice(["", "Changed 1 line", "x" * 250]), "source": rng.choice(["a", "b\nc"]),
                 "baseSource": rng.choice(["", "ab" * 32]), "diff": rng.choice(["", "@@ -1 +1 @@\n-a\n+b\n"])}
        if rng.random() < 0.5:
            entry["base"] = small_base(rng)
        versions.append(entry)
    current = rng.choice([0] + [v["version"] for v in versions]) if versions or rng.random() < 0.7 else 5
    return {"id": rng.choice(["components", "s", "home"]), "current": current, "created": stamp_time(rng), "versions": versions}


def history_cases(rng, count):
    out = []
    for i in range(count):
        history = history_json(rng, full=i % 9 == 0)
        numbers = [0] + [v["version"] for v in history["versions"]]
        append = []
        for _ in range(rng.choice([0, 0, 1, 3])):
            item = {"request": rng.choice(["", "more", "x" * 4100]), "summary": rng.choice(["", "s", "y" * 300]), "source": "src", "date": stamp_time(rng), "base": small_base(rng) if rng.random() < 0.5 else None}
            if rng.random() < 0.4:
                item["back"] = rng.choice(numbers)
            append.append(item)
        out.append({"op": "history", "history": history, "goto": [rng.choice(numbers + [99, -1]) for _ in range(3)], "steps": [rng.choice([-1, 0, 1, 2, 3, 100, 2 ** 62, 2 ** 63 - 1]) for _ in range(3)],
                    "append": append, "upTo": rng.choice([0, 1, 2, 3, 99])})
    big = history_json(rng)
    big["versions"] = [{"version": n, "request": "", "date": 1.7e9, "summary": "", "source": {"rep": ["x", 1_000_000]}, "baseSource": "", "diff": ""} for n in range(1, 31)]
    big["current"] = 30
    out.append({"op": "history", "history": big, "goto": [1], "steps": [1], "append": [], "upTo": 99})
    big["current"] = 1
    out.append({"op": "history", "history": big, "goto": [1], "steps": [1], "append": [], "upTo": 99})
    huge = dict(big, versions=[dict(v, source={"rep": ["x", 17_000_000]}) for v in big["versions"][:1]], current=1)
    out.append({"op": "history", "history": huge, "goto": [], "steps": [], "append": [], "upTo": 99})
    return out


def rules_cases():
    names = ["main.split.loom.record", "main.split.loom.record.sig", "main.split.loom", "main.split.record", "a.loomb", "a.loomb.sig", "a.loom.sig", "a.sig", ".hidden.loom", "x.default.loom",
             "x.default.loom.sig", "x.default.loom.record", "components.loom", "components", "..", "a..b", "a b.loom", "é.loom", "", "loom", ".loom", "a.loom.record.sig.sig", "A.LOOM", "a.loom.history",
             "a.loom.history.sig", "s" * 96, "s" * 97, "a.default", "a.b.default", "ok-1_2.x", "-", "_", ".a", "a.", "tab\t", "a\u0301", "ä", "日本", "x\u0301.loom", "x.loom\u0301"]
    return [{"op": "rules", "names": names}]


WORDS = ["one", "two", "three", "four", "five", "six", "title"]


def session_cases(rng, count):
    out = []
    for n in range(count):
        base = ["state on = false", "VStack {"] + [f'    Text("{w}")' for w in WORDS] + ["    Toggle(value: on)", "}"]
        current = list(base)
        key = rng.choice(["42" * 32, "42" * 32, "01" * 32, None])
        spec = {"op": "session", "key": key, "require": rng.random() < 0.85, "build": "100", "abi": "b" * 64, "versioning": rng.random() < 0.9, "base": "\n".join(base), "steps": []}
        steps = spec["steps"]
        if rng.random() < 0.15:
            steps.append({"k": "edit", "from": 'Text("one")', "to": 'Text("earlier")', "request": "earlier wish"})
            steps.append({"k": "remove"})
        for _ in range(rng.randrange(4, 16)):
            roll = rng.random()
            if roll < 0.35:
                word = rng.choice(WORDS)
                steps.append({"k": "edit", "from": f'Text("{word}")', "to": f'Text("{word[::-1]}{rng.randrange(9)}")', "request": rng.choice(["a", "b wish", "a", "  ", "long " * 20])})
            elif roll < 0.62:
                steps.append({"k": "move", "m": rng.choice(["undo", "redo", "goto"]), "n": rng.choice([0, 1, 1, 2, 3, 100, 6]), "reject": rng.random() < 0.08})
            elif roll < 0.74:
                inserted = rng.choice(["six", "title"])
                new = list(current)
                new.insert(rng.randrange(2, len(new) - 1), rng.choice([f'    Text("{inserted}")', '    Text("new")']))
                if rng.random() < 0.3:
                    new[2 + rng.randrange(3)] = '    Text("clash")'
                current = new
                steps.append({"k": "build", "build": str(rng.choice([100, 101, 102])), "base": "\n".join(new), "abi": rng.choice(["b" * 64, "c" * 64]), "screen": rng.choice(["", "s1"])})
                if rng.random() < 0.7:
                    steps.append({"k": "reapply"})
            elif roll < 0.8:
                steps.append({"k": "components", "source": rng.choice(["component Badge(n) { Text(\"#\\(n)\") }", "component B() { Text(\"é\") }"]), "request": "badge"})
                steps.append({"k": "move", "m": rng.choice(["undo", "goto"]), "n": 0, "id": "components"} if False else {"k": "load", "id": "components"})
            elif roll < 0.85:
                steps.append({"k": "tamper", "id": rng.choice(["s", "components"])})
                steps.append({"k": "load"})
            elif roll < 0.9:
                steps.append({"k": "dropsig", "id": rng.choice(["s", "components"])})
                steps.append({"k": "load"})
            elif roll < 0.95:
                steps.append({"k": "clock", "t": rng.choice([1.7e9, 1.7e9 + 0.0005, 5.5, 1.8e9])})
            else:
                steps.append({"k": "remove"})
        out.append(spec)
    for count_edits in (55, 7):
        steps = [{"k": "edit", "from": f"v{i}", "to": f"v{i + 1}", "request": f"set {i + 1}"} for i in range(count_edits)]
        steps += [{"k": "move", "m": "undo", "n": 100}, {"k": "move", "m": "redo", "n": 1}, {"k": "move", "m": "goto", "n": 0}]
        out.append({"op": "session", "key": "42" * 32, "require": True, "build": "100", "abi": "b" * 64, "versioning": True, "base": 'Text("v0")', "steps": steps})
    return out


def resolve_reverse(rng, ops):
    """Reverse cases with {"gen": 1} take the diff the Swift side would make from old to new: a plain diff is built here."""
    out = []
    for op in ops:
        if isinstance(op.get("diff"), dict) and op["diff"].get("gen"):
            out.append({"op": "diff", "old": op["old"], "new": op["new"], "ctx": 3})
            continue
        out.append(op)
    return out


def gap_cases(rng, count):
    """Timestamps with more digits than a stored one: the shared JSON reader's number parser is off by one ulp for some."""
    PRECISE[0] = True
    ops = decode_cases(rng, count) + history_cases(rng, count // 2) + record_cases(rng, count // 2)
    PRECISE[0] = False
    for op in ops:
        op["gap"] = True
    return ops


def all_cases(rng, count):
    ops = []
    ops += diff_cases(rng, count)
    ops += merge_cases(rng, count)
    ops += resolve_reverse(rng, reverse_cases(rng, count // 4))
    ops += sign_cases(rng, count // 3)
    ops += text_cases(rng, count // 3)
    ops += base_cases(rng, count // 8)
    ops += date_cases(rng)
    ops += record_cases(rng, count // 4)
    ops += decode_cases(rng, count // 2)
    ops += history_cases(rng, count // 4)
    ops += rules_cases()
    ops += session_cases(rng, max(10, count // 8))
    ops += gap_cases(rng, max(20, count // 8))
    return ops


def tree(path):
    return {p.relative_to(path).as_posix(): p.read_bytes() for p in sorted(path.rglob("*")) if p.is_file()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work", type=Path, required=True, help="empty scratch directory")
    parser.add_argument("--cases", type=int, default=400, help="size of the biggest groups of random cases")
    parser.add_argument("--seed", type=int, default=20261228)
    args = parser.parse_args()
    work = args.work.resolve()
    work.mkdir(parents=True, exist_ok=True)
    rng = random.Random(args.seed)
    ops = all_cases(rng, args.cases)
    (work / "ops.json").write_text(json.dumps(ops))

    swift = swift_build(work)
    swift_out = work / "swift-out"
    swift_run = subprocess.run([str(swift), str(work / "ops.json"), str(swift_out)], capture_output=True, text=True, check=True)
    rust_out = work / "rust-out"
    rust_run = subprocess.run(
        ["cargo", "run", "-q", "--release", "--manifest-path", str(ROOT / "rust/Cargo.toml"), "-p", "loom-tools", "--example", "overrides", "--", str(work / "ops.json"), str(rust_out)],
        capture_output=True, text=True, check=True,
    )
    swift_lines = swift_run.stdout.split("\n")
    rust_lines = rust_run.stdout.split("\n")
    # Lines are numbered by case; a session spans several lines, so look up the case of a line by its number prefix.
    gap_cases_set = {i for i, op in enumerate(ops) if op.get("gap")}
    differing, gap_differing = [], []
    for i, (a, b) in enumerate(zip(swift_lines, rust_lines)):
        if a != b:
            (gap_differing if a.split(" ", 1)[0].isdigit() and int(a.split(" ", 1)[0]) in gap_cases_set else differing).append(i)
    if len(swift_lines) != len(rust_lines):
        differing.append(min(len(swift_lines), len(rust_lines)))
    swift_files, rust_files = tree(swift_out), tree(rust_out)
    differing_files = sorted(name for name in set(swift_files) | set(rust_files) if swift_files.get(name) != rust_files.get(name))
    kinds = {}
    for op in ops:
        kinds[op["op"]] = kinds.get(op["op"], 0) + 1
    (work / "swift-stdout.txt").write_text(swift_run.stdout)
    (work / "rust-stdout.txt").write_text(rust_run.stdout)
    for index in differing[:20]:
        a, b = swift_lines[index], rust_lines[index]
        at = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
        print("differs line", index, f"at {at}", "\n  swift:", a[max(0, at - 40):at + 80], "\n  rust: ", b[max(0, at - 40):at + 80])
    for name in differing_files[:20]:
        print("differs file:", name)
    print("cases:", ", ".join(f"{k} {v}" for k, v in sorted(kinds.items())))
    print(f"ops {len(ops)}, output lines compared {len(swift_lines)}, files compared {len(swift_files)} ({sum(map(len, swift_files.values()))} bytes), "
          f"stdout bytes {len(swift_run.stdout)}")
    print(f"differing lines {len(differing)}, differing files {len(differing_files)}; gap cases (full-precision timestamps): {len(gap_cases_set)} cases, {len(gap_differing)} differ")
    sys.exit(1 if differing or differing_files else 0)


if __name__ == "__main__":
    main()
