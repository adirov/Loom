import AppKit
import CoreText
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private extension Value {
    subscript(field: String) -> Value? {
        guard case let .record(r) = self else { return nil }
        return r[field]
    }
}

final class TextFontInkTests: XCTestCase {
    private func run(_ expression: String, _ arguments: [Value] = [], trust: LoomTrust = .untrusted) throws -> Value {
        let doc = try LoomCompiler.compile("import text\nstate out = nil\non run(a, b, c) { out = \(expression) }\nText(\"\")")
        let runtime = LoomRule(document: doc, libraries: .standard, trust: trust)
        _ = runtime.handle("run", arguments + [Value](repeating: .null, count: 3 - arguments.count))
        XCTAssertNil(try XCTUnwrap(runtime.pageSession).actionError)
        return runtime.value(of: "out") ?? .null
    }

    private func rounded(_ size: CGFloat, _ weight: NSFont.Weight) -> NSFont {
        let font = NSFont.systemFont(ofSize: size, weight: weight)
        guard #available(macOS 10.15, *), let descriptor = font.fontDescriptor.withDesign(.rounded) else { return font }
        return NSFont(descriptor: descriptor, size: size) ?? font
    }

    func testFontMetricsEqualNSFont() throws {
        let cases: [(Value, NSFont)] = [
            (["size": 34, "weight": "bold", "design": "rounded"], rounded(34, .bold)),
            (["size": 22.667, "weight": "bold", "design": "rounded"], rounded(22.667, .bold)),
            (["size": 22, "weight": "bold", "design": "rounded"], rounded(22, .bold)),
            (["size": 13, "weight": "semibold", "design": "rounded"], rounded(13, .semibold)),
            (["size": 13, "weight": "medium"], .systemFont(ofSize: 13, weight: .medium)),
            (["size": 11, "weight": "medium"], .systemFont(ofSize: 11, weight: .medium)),
            (["size": 15, "name": "Menlo-Regular"], try XCTUnwrap(NSFont(name: "Menlo-Regular", size: 15))),
            (13, .systemFont(ofSize: 13)),
        ]
        for (value, font) in cases {
            guard case let .record(r) = try run("text.font(a)", [value]) else { return XCTFail("no record for \(value)") }
            XCTAssertEqual(r.count, 5)
            for (name, expected) in [("ascender", font.ascender), ("descender", font.descender), ("leading", font.leading), ("capHeight", font.capHeight), ("xHeight", font.xHeight)] {
                XCTAssertEqual(try XCTUnwrap(r[name]?.asDouble), Double(expected), accuracy: 0.0001, "\(name) \(value)")
            }
            XCTAssertLessThan(r["descender"]?.asDouble ?? 0, 0)
        }
    }

    private func rect(_ value: Value) throws -> CGRect {
        let v = try XCTUnwrap(value.asList?.compactMap(\.asDouble))
        XCTAssertEqual(v.count, 4)
        return CGRect(x: v[0], y: v[1], width: v[2], height: v[3])
    }

    private func assertSame(_ a: CGRect, _ b: CGRect, _ message: String) {
        for (x, y) in [(a.minX, b.minX), (a.minY, b.minY), (a.width, b.width), (a.height, b.height)] { XCTAssertEqual(x, y, accuracy: 0.001, message) }
    }

    func testInkEqualsTheGlyphPathBoundsFlippedAroundTheBaseline() throws {
        let value: Value = ["size": 22.667, "weight": "bold", "design": "rounded"]
        for text in ["$", "€", "0", ".", "gj", "fi"] {
            let line = CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: [.font: rounded(22.667, .bold)]))
            let bounds = CTLineGetBoundsWithOptions(line, [.useGlyphPathBounds])
            assertSame(try rect(run("text.ink(a, b)", [.string(text), value])), CGRect(x: bounds.minX, y: -bounds.maxY, width: bounds.width, height: bounds.height), text)
        }
        XCTAssertEqual(try run("text.ink(a, b)", [" ", value]), .null)
        XCTAssertEqual(try run("text.ink(a, b)", ["", value]), .null)
        XCTAssertEqual(try run("text.ink(a, b)", [.string(String(repeating: "a", count: 2000)), value]), .null)
    }

    func testScaledInkEqualsTheGlyphMaskOutlineBox() throws {
        let value: Value = ["size": 34, "weight": "bold", "design": "rounded"]
        for scale in [1, 2, 3] {
            for c in "0123456789.," {
                let expected = try XCTUnwrap(LoomTextMeasure.outline(String(c), font: rounded(34, .bold), scale: CGFloat(scale))).rect
                assertSame(try rect(run("text.ink(a, b, c)", [.string(String(c)), value, .int(scale)])), expected, "\(c) \(scale)")
            }
        }
        XCTAssertEqual(try run("text.ink(a, b, c)", [" ", value, 2]), .null)
        XCTAssertEqual(try run("text.ink(a, b, c)", ["1", value, 0]), .null)
    }

    func testClustersHonorTheTruncationOfTheFont() throws {
        for (truncation, first, last) in [("middle", "a", "z"), ("start", "\u{2026}", "z"), ("end", "a", "\u{2026}")] {
            let font: Value = ["size": 13, "truncation": .string(truncation)]
            let records = try XCTUnwrap(LoomTextMeasure.clusterValues(.string("abcdefghijklmnopqrstuvwxyz"), font: font, maxWidth: 80, lineLimit: 1).asList)
            XCTAssertEqual(records.first?["text"]?.asString, first, truncation)
            XCTAssertEqual(records.last?["text"]?.asString, last, truncation)
        }
    }

    func testClustersCountTheirGlyphsInVisualOrder() throws {
        let value: Value = ["size": 26, "weight": "medium"]
        for text in ["Zoe\u{308}", "x\u{308}\u{323}y", "office", "👨‍👩‍👧‍👦a", "مُحَمَّد", "ab مر cd", "one\ntwo"] {
            let records = try XCTUnwrap(run("text.clusters(a, b)", [.string(text), value]).asList)
            let shaped = try XCTUnwrap(LoomTextMeasure.shape(text, font: LoomTextMeasure.font(value), maxWidth: .greatestFiniteMagnitude, lineLimit: nil))
            for (li, line) in shaped.lines.enumerated() {
                let own = records.filter { $0["line"] == .int(li) }
                XCTAssertEqual(own.compactMap { $0["glyphs"]?.asInt }.reduce(0, +), CTLineGetGlyphCount(line), text)
                var next = 0
                for r in own {
                    XCTAssertEqual(r["glyphIndex"], .int(next), text)
                    next += r["glyphs"]?.asInt ?? 0
                }
            }
        }
        func last(_ text: String) throws -> Int? { try run("text.clusters(a, b)", [.string(text), value]).asList?.last?["glyphs"]?.asInt }
        func glyphCount(_ text: String) -> Int { CTLineGetGlyphCount(CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: [.font: LoomTextMeasure.font(value)]))) }
        XCTAssertEqual(try last("Zoe\u{308}"), glyphCount("e\u{308}"))
        XCTAssertEqual(try last("x\u{323}"), glyphCount("x\u{323}"))
        XCTAssertEqual(try last("👨‍👩‍👧‍👦"), 1)
        let menlo: Value = ["size": 26, "name": "Menlo-Regular"]
        XCTAssertEqual(try run("text.clusters(a, b)", ["ab", menlo]).asList?.compactMap { $0["glyphs"]?.asInt }, [1, 1])
    }
}
