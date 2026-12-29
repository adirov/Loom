#if !canImport(CoreText)
import Foundation
@testable import LoomCore
@testable import LoomUI
import XCTest

final class SpanShaperTests: XCTestCase {
    func testLabelEqualityMergesSpansAndReleasesUncachedFont() {
        typealias Label = LoomCoreTextBackend.Label
        weak var marker: LoomFont?
        func compare() {
            let face = LoomFont(name: "Marker", size: 13, ascender: 12, descender: -3, capHeight: 9)
            marker = face
            let whole = Label(spans: [.init("hello", font: face)])
            XCTAssertTrue(whole.extractingLinks().links.isEmpty)
            let first = Label.Span("he", font: face)
            var last = Label.Span("llo", font: face)
            XCTAssertEqual(whole, Label(spans: [first, last]))
            last.underline = true
            XCTAssertNotEqual(whole, Label(spans: [first, last]))
        }
        compare()
        XCTAssertNil(marker)
    }

    func testShapingReleasesUncachedFont() {
        weak var marker: LoomFont?
        func shape(_ runs: [LoomRun]) {
            let face = LoomFont(name: "Marker", size: 13, ascender: 12, descender: -3, capHeight: 9)
            marker = face
            let rich = LoomRichText(string: "hello", runs: runs)
            let request = LoomTextRequest(text: LoomParsedSpans(rich), font: FontSpec(size: 13), maxWidth: 120, lineLimit: 0, alignment: .leading)
            let backend = LoomCoreTextBackend()
            XCTAssertNotNil(backend.coreLayout(request, theme: .light, nativeFont: face, nativeInk: .black))
        }
        shape([])
        XCTAssertNil(marker)
        var quote = LoomRun(location: 0, length: 5)
        quote.quote = LoomQuote(id: "q", color: .token("accent"))
        shape([quote])
        XCTAssertNil(marker)
    }

    private let font = LoomFont(name: "Fixed", size: 13, ascender: 12, descender: -3, capHeight: 9)

    func testSpansMatchExactlyWhereFoundationFindsTheirFieldsEqual() {
        let values: [Any] = [font, LoomFont(face: font.face, size: 13, metrics: font.metrics), LoomColor.black, LoomColor(red: 0, green: 0, blue: 0), LoomColor.white,
                             1, 1.0, CGFloat(1), true, false, "1", NSArray(object: 1), NSArray(object: true), (1, 2)]
        for (a, b) in values.flatMap({ a in values.map { (a, $0) } }) {
            let first: LoomSpanStorage.Fields = [.font: font, .link: a], second: LoomSpanStorage.Fields = [.font: font, .link: b]
            XCTAssertEqual(LoomSpanStorage(string: "a", attributes: first) == LoomSpanStorage(string: "a", attributes: second), (first as NSDictionary).isEqual(second as NSDictionary), "\(a) \(b)")
        }
    }

    func testPlainTextKeepsItsStringAndBaseFont() throws {
        let rich = LoomRichText(string: "hello world", runs: [])
        let shaped = try XCTUnwrap(LoomSpanShaper.attributed(rich, font: FontSpec(size: 13), color: nil, theme: .light, resolvesInk: true, nativeFont: font, nativeInk: .black))
        XCTAssertEqual(shaped.text.string, "hello world")
        XCTAssertTrue(shaped.links.isEmpty)
        XCTAssertTrue(shaped.emojis.isEmpty)
        let attributes = shaped.text.attributes(at: 0, effectiveRange: nil)
        XCTAssertEqual(attributes[.font] as? LoomFont, font)
        XCTAssertEqual(attributes[.foregroundColor] as? LoomColor, .black)
    }

    func testLinksAndEmojiAreCollectedWithTheirRanges() throws {
        var link = LoomRun(location: 0, length: 4), emoji = LoomRun(location: 5, length: 1)
        link.link = "telegram.org"
        emoji.emoji = "7"
        let rich = LoomRichText(string: "link \u{FFFC} end", runs: [link, emoji])
        let shaped = try XCTUnwrap(LoomSpanShaper.attributed(rich, font: FontSpec(size: 13), color: nil, theme: .light, resolvesInk: true, nativeFont: font, nativeInk: .black))
        XCTAssertEqual(shaped.links.map(\.target), ["telegram.org"])
        XCTAssertEqual(shaped.links.map(\.range), [NSRange(location: 0, length: 4)])
        XCTAssertEqual(shaped.emojis.map(\.id), ["7"])
        XCTAssertEqual(shaped.emojis.map(\.range), [NSRange(location: 5, length: 1)])
        XCTAssertEqual(shaped.text.attribute(.foregroundColor, at: 5, effectiveRange: nil) as? LoomColor, .clear)
    }

    func testOverlappingAttributesRestoreIndependentValuesAcrossEmoji() throws {
        var outer = LoomRun(location: 0, length: 5)
        outer.kern = 2
        outer.strike = true
        var inner = LoomRun(location: 1, length: 2)
        inner.emoji = "7"
        inner.kern = 0
        var link = LoomRun(location: 0, length: 4)
        link.link = "telegram.org"
        let rich = LoomRichText(string: "a🙂bcd", runs: [outer, link, inner])
        let shaped = try XCTUnwrap(LoomSpanShaper.attributed(rich, font: FontSpec(size: 13), color: nil, theme: .light,
                                                            resolvesInk: true, nativeFont: font, nativeInk: .black))
        let label = LoomCoreTextBackend.Label(input: shaped.source)
        let hidden = label.hidingGlyphs(in: [NSRange(location: 4, length: 2), NSRange(location: 3, length: 2)])
        let kern: [Double?] = [2, 0, 0, 2, 2, nil]
        for index in kern.indices {
            for source in [label.source, hidden.source] {
                XCTAssertEqual(source.attribute(.kern, at: index, effectiveRange: nil) as? Double, kern[index])
                XCTAssertEqual(source.attribute(.strikethroughStyle, at: index, effectiveRange: nil) != nil, index < 5)
                XCTAssertEqual(source.attribute(.font, at: index, effectiveRange: nil) as? LoomFont, font)
            }
            if index > 0 {
                XCTAssertEqual(hidden.source.attribute(.foregroundColor, at: index, effectiveRange: nil) as? LoomColor, .clear)
            }
        }
        XCTAssertEqual(label.source.attribute(.foregroundColor, at: 4, effectiveRange: nil) as? LoomColor, .black)
        XCTAssertEqual(shaped.links.map(\.range), [link.range])
        XCTAssertEqual(shaped.emojis.map(\.range), [inner.range])
    }

    func testQuotedParagraphStrikesTextButSkipsTheEmojiRun() throws {
        var quote = LoomRun(location: 0, length: 3)
        quote.quote = LoomQuote(id: "q", color: .token("accent"))
        quote.strike = true
        var emoji = LoomRun(location: 3, length: 2)
        emoji.emoji = "7"
        emoji.strike = true
        let spans = LoomParsedSpans(LoomRichText(string: "abc🙂", runs: [quote, emoji]))
        let faces = LoomCoreTextBackend.NativeFaces(bold: font, italic: font, boldItalic: font, mono: font)
        let paragraph = try XCTUnwrap(LoomCoreTextBackend.quotedParagraph(spans, font: font, ink: .black, faces: faces, headerFont: font))
        let source = paragraph.label.source
        XCTAssertEqual(source.attribute(.strikethroughStyle, at: 2, effectiveRange: nil) as? Bool, true)
        XCTAssertNil(source.attribute(.strikethroughStyle, at: 3, effectiveRange: nil))
        XCTAssertEqual(paragraph.emojis.map(\.range), [emoji.range])
    }

    func testUnsupportedRunsAreRejectedWithoutNativeFaces() {
        var spoiler = LoomRun(location: 0, length: 3)
        spoiler.spoiler = true
        let rich = LoomRichText(string: "secret", runs: [spoiler])
        XCTAssertNil(LoomSpanShaper.attributed(rich, font: FontSpec(size: 13), color: nil, theme: .light, resolvesInk: true, nativeFont: font))
        let faces = LoomCoreTextBackend.NativeFaces(bold: font, italic: font, boldItalic: font, mono: font)
        XCTAssertNotNil(LoomSpanShaper.attributed(rich, font: FontSpec(size: 13), color: nil, theme: .light, resolvesInk: true, nativeFont: font, nativeFaces: faces))
    }

    func testStrikeIsWrittenOnlyWithoutNativeFaces() throws {
        var struck = LoomRun(location: 0, length: 3)
        struck.strike = true
        let rich = LoomRichText(string: "old text", runs: [struck])
        let plain = try XCTUnwrap(LoomSpanShaper.attributed(rich, font: FontSpec(size: 13), color: nil, theme: .light, resolvesInk: false, nativeFont: font))
        XCTAssertEqual(plain.text.attribute(.strikethroughStyle, at: 0, effectiveRange: nil) as? Int, LoomTextInk.singleLine)
        let faces = LoomCoreTextBackend.NativeFaces(bold: font, italic: font, boldItalic: font, mono: font)
        let native = try XCTUnwrap(LoomSpanShaper.attributed(rich, font: FontSpec(size: 13), color: nil, theme: .light, resolvesInk: false, nativeFont: font, nativeFaces: faces))
        XCTAssertNil(native.text.attribute(.strikethroughStyle, at: 0, effectiveRange: nil))
    }
}
#endif
