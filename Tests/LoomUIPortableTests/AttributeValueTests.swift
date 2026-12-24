#if LOOM_PORTABLE && !canImport(CoreText)
import Foundation
import LoomCore
@testable import LoomUI
import XCTest

final class AttributeValueTests: XCTestCase {
    func testTouchingRunsWithTheirOwnFontsAndColorsStayApart() {
        for step in 0 ..< 3000 {
            let size = CGFloat(8 + step % 40), text = NSMutableAttributedString(string: "aabb")
            text.addAttributes([.font: LoomFont.systemFont(ofSize: size), .foregroundColor: LoomColor(red: CGFloat(step % 7) / 7, green: 0, blue: 0, alpha: 1)], range: NSRange(location: 0, length: 2))
            text.addAttributes([.font: LoomFont.systemFont(ofSize: size, weight: .bold), .foregroundColor: LoomColor(red: CGFloat(step % 5) / 5, green: 1, blue: 0, alpha: 1)], range: NSRange(location: 2, length: 2))
            var fonts: [LoomFont] = []
            text.enumerateAttribute(.font, in: NSRange(location: 0, length: 4)) { value, _, _ in LoomFont.attribute(value).map { fonts.append($0) } }
            XCTAssertEqual(fonts.map(\.face.weight), [.regular, .bold])
        }
    }

    func testValuesAddedOneByOneStayApart() {
        for step in 0 ..< 3000 {
            let text = NSMutableAttributedString(string: "aabb"), level = CGFloat(step % 9) / 8
            for (start, weight) in [(0, LoomFontWeight.regular), (2, .bold)] {
                let range = NSRange(location: start, length: 2)
                text.addAttribute(.font, value: LoomFont.systemFont(ofSize: CGFloat(8 + step % 40), weight: weight), range: range)
                text.addAttribute(.foregroundColor, value: LoomColor(red: level, green: CGFloat(start), blue: 0, alpha: 1), range: range)
            }
            var runs = 0
            text.enumerateAttributes(in: NSRange(location: 0, length: 4)) { _, _, _ in runs += 1 }
            XCTAssertEqual(runs, 2)
        }
    }

    func testValuesWithoutAnySetBitAreCompared() {
        for color in [LoomColor.black, .white, .clear, LoomColor(red: 0.5, green: 0, blue: 0)] {
            let text = NSMutableAttributedString(string: "aabb")
            text.addAttribute(.foregroundColor, value: LoomColor.clear, range: NSRange(location: 0, length: 2))
            text.addAttribute(.foregroundColor, value: color, range: NSRange(location: 2, length: 2))
            var colors: [LoomColor] = []
            text.enumerateAttribute(.foregroundColor, in: NSRange(location: 0, length: 4)) { value, _, _ in (value as? LoomColor).map { colors.append($0) } }
            XCTAssertEqual(colors, color == .clear ? [.clear] : [.clear, color])
        }
    }

    private func runs(_ values: [Any]) -> Int {
        let label = LoomCoreTextBackend.Label(spans: values.map { value in
            var span = LoomCoreTextBackend.Label.Span("aa", font: .systemFont(ofSize: 13))
            span.linkValue = value
            return span
        })
        var runs = 0
        label.bridged.enumerateAttributes(in: NSRange(location: 0, length: label.length)) { _, _, _ in runs += 1 }
        return runs
    }

    func testTouchingQuotesAreCompared() {
        func quote(_ id: Int) -> TextViewBlockQuoteData { TextViewBlockQuoteData(id: id, colors: LoomQuoteColors(main: .black)) }
        XCTAssertEqual(runs([quote(0), quote(1)]), 2)
        XCTAssertEqual(runs([quote(1), quote(1)]), 1)
    }

    func testTouchingDatesAreCompared() {
        for date in ["", "24.12.2026", "24 December 2026"] {
            let first = TextViewFormattedDateData(text: "today", date: 1, fullDate: date), second = TextViewFormattedDateData(text: "today", date: 1, fullDate: date)
            XCTAssertEqual(runs([first, second]), 2)
            XCTAssertEqual(runs([first, first]), 1)
        }
    }

    func testTouchingLinksOfAnyKindAreComparedAndReadBack() {
        enum Target: Equatable { case peer(Int), address(String) }
        struct Place: Hashable { let url: String }
        let targets = [Target.peer(1), .peer(2), .address("https://telegram.org/faq"), .address("https://telegram.org/faq")]
        let places = [Place(url: "https://telegram.org/faq"), Place(url: "https://telegram.org/api"), Place(url: "https://telegram.org/api")]
        func label(_ values: [Any]) -> LoomCoreTextBackend.Label {
            LoomCoreTextBackend.Label(spans: values.map { value in
                var span = LoomCoreTextBackend.Label.Span("aa", font: .systemFont(ofSize: 13))
                span.linkValue = value
                return span
            })
        }
        for _ in 0 ..< 1000 {
            XCTAssertEqual(Set(label(targets).extractingLinks().values.compactMap { $0 as? Target }.map { "\($0)" }).count, 3)
            XCTAssertEqual(label(places).extractingLinks().values as? [Place], [places[0], places[1]])
        }
        for step in 0 ..< 3000 {
            let text = NSMutableAttributedString(string: "aabbcc")
            for start in 0 ..< 3 { text.addAttribute(.link, value: LoomAttributeValue.stored(Place(url: "https://example.com/\(step + start)")), range: NSRange(location: start * 2, length: 2)) }
            text.replaceCharacters(in: NSRange(location: 2, length: 2), with: label([Place(url: "https://example.com/\(step + 5)")]).bridged)
            text.deleteCharacters(in: NSRange(location: 2, length: 2))
            var urls: [String?] = []
            text.enumerateAttribute(.link, in: NSRange(location: 0, length: 4)) { value, _, _ in urls.append(value.flatMap { LoomAttributeValue.restored($0) as? Place }?.url) }
            XCTAssertEqual(urls, ["https://example.com/\(step)", "https://example.com/\(step + 2)"])
        }
        var plain = LoomCoreTextBackend.Label.Span("aa", font: .systemFont(ofSize: 13))
        plain.link = "https://telegram.org"
        XCTAssertEqual(LoomCoreTextBackend.Label(spans: [plain]).bridged.attribute(.link, at: 0, effectiveRange: nil) as? String, "https://telegram.org")
    }

    func testTouchingLetterSpacingsAreCompared() throws {
        let kerned: [Value] = [("aa", 1), ("bb", 2), ("cc", 2)].map { .record(["text": .string($0.0), "kern": .int($0.1)]) }
        let label = try XCTUnwrap(LoomCoreTextBackend.Label.spans(.list(kerned), font: FontSpec(size: 14), theme: .light))
        var kerns: [Double] = []
        label.bridged.enumerateAttribute(.kern, in: NSRange(location: 0, length: 6)) { value, _, _ in (value as? Double).map { kerns.append($0) } }
        XCTAssertEqual(kerns, [1, 2])
        let filled: [Value] = [.record(["text": .string("aa "), "kern": .int(1)]), .record(["text": .string("bb"), "background": .string("accent")])]
        for spans in [kerned, filled] {
            let key = TextKey(text: "", font: FontSpec(size: 14), lineLimit: 0, align: .start, strike: false, underline: false, spans: .list(spans))
            XCTAssertEqual(try XCTUnwrap(TextSystem(theme: .light).box(for: key, width: 300)).lines.count, 1)
        }
    }

    func testFoundationKnowsEveryAttributeOfASpan() {
        var span = LoomCoreTextBackend.Label.Span("aa", font: .systemFont(ofSize: 13), color: .black, underline: true)
        span.background = .white
        span.strikethrough = true
        span.baseline = 1
        span.kern = 1
        span.identity = 1
        span.alignment = .center
        span.spacer = LoomTextSpacer(width: 16, ascent: 10, descent: 2)
        span.linkValue = TextViewFormattedDateData(text: "today", date: 1)
        let text = LoomCoreTextBackend.Label(spans: [span]).bridged, fields = text.attributes(at: 0, effectiveRange: nil)
        XCTAssertEqual(fields.count, 11)
        for (key, value) in fields { XCTAssertTrue(value is LoomAttributeValue || value is NSNumber, key.rawValue) }
        XCTAssertEqual(LoomTypesetter.line(text).glyphs.first?.style.attachment, 16)
    }

    func testTouchingAttachmentsStayApart() {
        for step in 0 ..< 3000 {
            let text = NSMutableAttributedString(string: "aabb")
            for start in [0, 2] {
                let attachment = LoomTextInlineAttachment(identifier: "\(step)", size: CGSize(width: step, height: start), text: "face")
                text.addAttribute(.attachment, value: attachment, range: NSRange(location: start, length: 2))
            }
            var heights: [CGFloat] = []
            text.enumerateAttribute(.attachment, in: NSRange(location: 0, length: 4)) { value, _, _ in (value as? LoomTextInlineAttachment).map { heights.append($0.size.height) } }
            XCTAssertEqual(heights, [0, 2])
        }
    }

    func testLetterSpacingTypedAsCGFloatIsKeptAsANumber() {
        let editor = LoomTypesetEditor()
        for (letter, kern) in [("a", 1), ("b", 2), ("c", 2)] as [(String, CGFloat)] {
            editor.typingAttributes[.kern] = kern
            editor.insert(letter, replacing: NSRange(location: NSNotFound, length: 0))
        }
        let kerns = (0..<3).map { editor.attributedText.attribute(.kern, at: $0, effectiveRange: nil) }
        XCTAssertEqual(kerns.map { $0 as? Double }, [1, 2, 2])
    }

    func testTouchingRunsWithEqualValuesJoin() {
        let text = NSMutableAttributedString(string: "aabb")
        for start in [0, 2] {
            text.addAttributes([.font: LoomFont.systemFont(ofSize: 13), .foregroundColor: LoomColor(red: 0, green: 0, blue: 1, alpha: 1)], range: NSRange(location: start, length: 2))
        }
        var runs = 0
        text.enumerateAttributes(in: NSRange(location: 0, length: 4)) { _, _, _ in runs += 1 }
        XCTAssertEqual(runs, 1)
        XCTAssertTrue((LoomFont.systemFont(ofSize: 13) as AnyObject) is NSObject)
        XCTAssertTrue((LoomColor.black as AnyObject) is NSObject)
        XCTAssertEqual(Set([LoomColor.black, LoomColor(red: 0, green: 0, blue: 0), .white]).count, 2)
        XCTAssertNotEqual(LoomFont.systemFont(ofSize: 13), .systemFont(ofSize: 14))
    }
}
#endif
