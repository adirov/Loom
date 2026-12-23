import AppKit
import XCTest
@testable import LoomCore
@testable import LoomUI

final class StreamingLineTests: XCTestCase {
    private func render(_ system: TextSystem, _ body: String, _ tail: String, width: CGFloat = 340, weight: String = "semibold") throws -> TextBox {
        system.sharedBoxes = nil
        var key = TextKey(text: "", font: FontSpec(size: 14), lineLimit: 0, align: .start, strike: false, underline: false)
        key.markdown = "rich"
        key.spans = .list([.record(["text": .string(body), "weight": .string(weight)]), .record(["text": .string(tail)])])
        return try XCTUnwrap(system.layout(key, width: width, generation: nil))
    }

    func testReusesOnlyStableLines() throws {
        let system = TextSystem(theme: .light)
        let body = String(repeating: "Hello привет 日本語 👍🏽 عندما نلتقي test ", count: 100)
        var last = try render(system, body, "first")
        for tail in ["some much longer text here", "x", "👩‍💻 e\u{301}", "مرحبا"] {
            let box = try render(system, body, tail)
            XCTAssertTrue(box.lines[0] === last.lines[0])
            compare(box, try render(TextSystem(theme: .light), body, tail))
            last = box
        }
        compare(try render(system, body, "end", weight: "regular"), try render(TextSystem(theme: .light), body, "end", weight: "regular"))
        compare(try render(system, body, "end", width: 321), try render(TextSystem(theme: .light), body, "end", width: 321))
    }

    func testAlternatingWidths() throws {
        let system = TextSystem(theme: .light)
        let body = String(repeating: "Some longer text 日本語 abc مرحبا ", count: 60)
        let first = try render(system, body, "first", width: 356)
        let second = try render(system, body, "first", width: 354)
        for (width, original) in [(CGFloat(356), first), (CGFloat(354), second)] {
            let next = try render(system, body, "next", width: width)
            XCTAssertTrue(original.lines[0] === next.lines[0])
            compare(next, try render(TextSystem(theme: .light), body, "next", width: width))
        }
    }

    func testChangingTailMatchesFullLayout() throws {
        let system = TextSystem(theme: .light)
        let unit = "Some text привет 👍🏽 日本語 hello مرحبا (12) 👩‍💻 hello "
        let body = String(repeating: unit, count: 40)
        let suffix = String(repeating: unit, count: 5)
        for n in Array(stride(from: 0, to: suffix.count, by: 9)) + [23, 140, 0] {
            let tail = String(suffix.prefix(n))
            compare(try render(system, body, tail), try render(TextSystem(theme: .light), body, tail))
        }
        let edited = "Changed " + body.dropFirst(8)
        compare(try render(system, edited, "end"), try render(TextSystem(theme: .light), edited, "end"))
    }

    func testEveryFinishedParagraphKeepsItsLines() throws {
        for (separator, keeps) in [("\n", true), ("\r\n", true), ("\n1. ", true), ("\n\n", true), ("\u{2067}", false), ("\r", false)] {
            let system = TextSystem(theme: .light)
            let body = "(1) " + String(repeating: "Some longer text " + separator, count: 100)
            let first = try render(system, body, "first")
            let next = try render(system, body, "next")
            XCTAssertEqual(first.lines[0] === next.lines[0], keeps, separator.debugDescription)
            compare(next, try render(TextSystem(theme: .light), body, "next"), separator.debugDescription)
        }
    }

    func testOnlyTheEditedParagraphIsBrokenAgain() throws {
        let system = TextSystem(theme: .light)
        var paragraphs = (0..<20).map { String(repeating: "Paragraph \($0) has words that wrap. ", count: 4) + "\n" }
        let first = try render(system, paragraphs.joined(), "end")
        paragraphs[12] = String(paragraphs[12].dropLast(9)) + "is finished.\n"
        let next = try render(system, paragraphs.joined(), "end")
        let kept = zip(first.lines, next.lines).prefix { $0 === $1 }.count
        let start = paragraphs[..<12].joined().utf16.count
        XCTAssertGreaterThanOrEqual(try XCTUnwrap(next.lines[kept - 1]).characterRange.location, start)
        XCTAssertLessThan(next.lines[kept].characterRange.location, start + paragraphs[12].utf16.count)
        compare(next, try render(TextSystem(theme: .light), paragraphs.joined(), "end"))
    }

    func testRandomEditsMatchAFullLayout() throws {
        let words = ["the", "AVATAR", "office", "naïve", "e\u{301}te\u{301}", "привет", "ГОСТ", "12", "3.5", "1,000", "—", "«a»", "(", ")", "[x]", "https://t.me/a/long/path?c=d", "extraordinarily",
                     "عندما", "مرحبا", "שלום", "日本語", "「引用」", "ภาษาไทยไม่มีช่องว่าง", "한국어", "👍🏽", "👩‍💻", "🇺🇦", "**bold", "text**", "`code`", "[a](https://t.me)", "||", "~~"]
        let breaks = ["\n", "\n\n", "\n- ", "\n1. ", "\n> ", "\n```\n", "\r\n", "\u{2028}", "\r", "\u{200F}", "\u{2067}", "\u{2069}", ""]
        let styles: [[String: Value]] = [["weight": .string("semibold")], ["italic": .bool(true)], ["code": .bool(true), "background": .string("#8040c080")], ["link": .string("https://t.me")],
                                         ["strike": .bool(true)], ["emoji": .string("1")], ["color": .string("#d02040")], ["size": .int(17)], ["underline": .bool(true)], ["spoiler": .bool(true)], ["image": .string("icon")], ["quote": .record(["id": .string("a"), "header": .string("Swift"), "code": .bool(true)])],
                                         ["quote": .record(["id": .string("b"), "space": .int(9)])]]
        var light = LoomTheme.light, dark = LoomTheme.dark
        let icon = try XCTUnwrap(CGContext(data: nil, width: 40, height: 20, bitsPerComponent: 8, bytesPerRow: 0, space: LoomRasterSpace.sRGB, bitmapInfo: LoomBitmap.bgra)?.makeImage())
        light.images = { $0 == "icon" ? icon : nil }
        dark.images = light.images
        var random = SplitMix(seed: 500), kept = 0, whole = 0
        for document in 0..<60 {
            let simple = document % 2 == 0
            func part() -> (text: String, style: [String: Value]) {
                let count = Int.random(in: 1...12, using: &random)
                let text = (0..<count).map { _ in (simple ? words[..<9] : words[...]).randomElement(using: &random)! + " " }.joined()
                let ending = Int.random(in: 0..<7, using: &random) == 0 ? (simple ? breaks[..<4] : breaks[...]).randomElement(using: &random)! : ""
                return (text + ending, Int.random(in: 0..<3, using: &random) == 0 ? styles.randomElement(using: &random)! : [:])
            }
            let widths = [CGFloat(Int.random(in: 120...460, using: &random)), CGFloat(Int.random(in: 120...460, using: &random))]
            let system = TextSystem(theme: light)
            system.sharedBoxes = nil
            var parts = (0..<Int.random(in: 40...70, using: &random)).map { _ in part() }
            var last: [CGFloat: TextBox] = [:]
            for step in 0..<10 {
                switch Int.random(in: 0..<10, using: &random) {
                case 0...4: parts += (0..<Int.random(in: 1...3, using: &random)).map { _ in part() }
                case 5, 6: parts[parts.count - 1] = part()
                case 7: parts.removeLast(Int.random(in: 1...4, using: &random))
                case 8: parts[Int.random(in: parts.indices, using: &random)].style = styles.randomElement(using: &random)!
                default: parts[Int.random(in: parts.indices, using: &random)] = part()
                }
                if Int.random(in: 0..<16, using: &random) == 0 { system.theme = system.theme.isDark ? light : dark }
                var key = TextKey(text: "", font: FontSpec(size: 14), lineLimit: 0, align: [.start, .center, .end][document % 3], strike: false, underline: false)
                if document % 5 > 0 { key.markdown = "rich" }
                if document % 5 > 1 {
                    key.spans = .list(parts.map { .record($0.style.merging(["text": .string($0.text)]) { $1 }) })
                } else {
                    key.text = parts.map(\.text).joined()
                }
                let width = widths[Int.random(in: 0..<4, using: &random) == 0 ? 1 : 0]
                let fresh = TextSystem(theme: system.theme)
                fresh.sharedBoxes = nil
                let box = try XCTUnwrap(system.layout(key, width: width, generation: nil)), full = try XCTUnwrap(fresh.layout(key, width: width, generation: nil))
                compare(box, full, "document \(document), step \(step)")
                if let last = last[width] { kept += zip(box.lines, last.lines).prefix { $0 === $1 }.count }
                whole += box.lines.count
                last[width] = box
            }
        }
        XCTAssertGreaterThan(kept, whole / 3)
    }

    func testItalicSpansKeepTheirOwnFonts() throws {
        let italic: Value = .record(["text": .string("plain "), "italic": .bool(true)])
        let heavy: Value = .record(["text": .string("heavy "), "italic": .bool(true), "weight": .string("semibold")])
        let code: Value = .record(["text": .string("code "), "italic": .bool(true), "code": .bool(true)])
        let spans = [italic, heavy, italic, code, code, heavy, italic]
        let together = try fontNames(spans)
        let apart = try spans.flatMap { try fontNames([$0]) }
        XCTAssertEqual(together, apart)
        XCTAssertEqual(Set(together).count, 3)
    }

    private func fontNames(_ spans: [Value]) throws -> [String] {
        let system = TextSystem(theme: .light)
        system.sharedBoxes = nil
        var key = TextKey(text: "", font: FontSpec(size: 14), lineLimit: 0, align: .start, strike: false, underline: false)
        key.markdown = "rich"
        key.spans = .list(spans)
        let box = try XCTUnwrap(system.layout(key, width: 2_000, generation: nil))
        let line = try XCTUnwrap(box.lines.first)
        var names: [String] = []
        for run in CTLineGetGlyphRuns(line) as! [CTRun] {
            let font = (CTRunGetAttributes(run) as NSDictionary)[kCTFontAttributeName] as! CTFont
            let name = "\(CTFontCopyPostScriptName(font)) \(CTFontGetSize(font))"
            let range = CTRunGetStringRange(run)
            for i in range.location..<range.location + range.length where box.string.character(at: i) == 32 {
                names.append(name)
            }
        }
        return names
    }

    private struct Glyphs: Equatable {
        let ids: [CGGlyph], places: [CGPoint], indices: [CFIndex], attributes: NSDictionary

        init(_ run: CTRun) {
            let all = CFRange(location: 0, length: CTRunGetGlyphCount(run))
            var ids = [CGGlyph](repeating: 0, count: all.length), places = [CGPoint](repeating: .zero, count: all.length), indices = [CFIndex](repeating: 0, count: all.length)
            CTRunGetGlyphs(run, all, &ids)
            CTRunGetPositions(run, all, &places)
            CTRunGetStringIndices(run, all, &indices)
            (self.ids, self.places, self.indices, attributes) = (ids, places, indices, CTRunGetAttributes(run) as NSDictionary)
        }
    }

    private func compare(_ box: TextBox, _ full: TextBox, _ message: String = "") {
        XCTAssertEqual(box.size, full.size, message)
        XCTAssertEqual(box.origins, full.origins, message)
        XCTAssertEqual(box.quotes.map(\.frame), full.quotes.map(\.frame), message)
        XCTAssertEqual(box.lines.map(\.characterRange), full.lines.map(\.characterRange), message)
        for (index, (a, b)) in zip(box.lines, full.lines).enumerated() where a !== b {
            let runs = (CTLineGetGlyphRuns(a) as! [CTRun], CTLineGetGlyphRuns(b) as! [CTRun])
            XCTAssertTrue(runs.0.map(Glyphs.init) == runs.1.map(Glyphs.init), "\(message) line \(index)")
            XCTAssertEqual(CTLineGetTypographicBounds(a, nil, nil, nil), CTLineGetTypographicBounds(b, nil, nil, nil), message)
            XCTAssertEqual(CTLineGetTrailingWhitespaceWidth(a), CTLineGetTrailingWhitespaceWidth(b), message)
        }
    }
}

extension SplitMix: RandomNumberGenerator {}
