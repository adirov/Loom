#if !canImport(CoreText)
import Foundation
@testable import LoomCore
@testable import LoomUI
import XCTest

final class PortableParagraphTests: XCTestCase {
    private let font = LoomFont(name: "Fixed", size: 13, ascender: 12, descender: -3, capHeight: 9)

    override func setUp() {
        super.setUp()
        let previous = LoomTextShapers.current
        LoomTextShapers.current = FixedShaper()
        addTeardownBlock { LoomTextShapers.current = previous }
    }

    func testAQuoteRequestKeepsItsHeaderAndBox() throws {
        var quote = LoomQuote(id: "q", color: .token("accent"))
        quote.header = "Swift"
        quote.code = true
        var run = LoomRun(location: 0, length: 9)
        run.quote = quote
        let text = LoomParsedSpans(LoomRichText(string: "let x = 1", runs: [run]))
        let request = LoomTextRequest(text: text, font: FontSpec(size: 13), maxWidth: 200, lineLimit: 0, alignment: .leading)
        let layout = try XCTUnwrap(LoomCoreTextBackend.shared.coreLayout(request, theme: .light, nativeFont: font))
        let box = try XCTUnwrap(layout.host.quotes.first)
        XCTAssertEqual(box.headerText, "Swift")
        XCTAssertTrue(box.code)
        XCTAssertGreaterThan(box.frame.height, layout.lineHeight)
        XCTAssertGreaterThan(layout.lineGeometry.first?.origin.x ?? 0, 0)
    }

    func testFittingKeepsTheLastColorAndOnlyWholeCharacters() {
        typealias Label = LoomCoreTextBackend.Label
        let label = Label(spans: [.init("a🙂", font: font, color: .black), .init("bc", font: font, color: .white)])
        let fit = label.fitting(width: 40)
        XCTAssertTrue(fit.truncated)
        XCTAssertEqual(fit.label.string, "a🙂…")
        XCTAssertEqual(fit.label.foreground(at: 3), .white)
        XCTAssertEqual(label.fitting(width: 50).label, label)
    }

    func testAChangedAlignmentOrLimitRepositionsTheLabel() throws {
        typealias Layout = LoomCoreTextBackend.LabelLayout
        let label = LoomCoreTextBackend.Label("a\nlong", font: font)
        let first = Layout(label, lineLimit: 2, width: 100)
        let centered = Layout.reusing(first, label, lineLimit: 2, width: 100, alignment: .center)
        XCTAssertFalse(first === centered)
        XCTAssertEqual(centered.numberOfLines, 2)
        let line = try XCTUnwrap(centered.firstLine)
        XCTAssertEqual(centered.penOffset(line.line, width: 40), 15)
        XCTAssertEqual(centered.origins.first?.x, 15)
        XCTAssertEqual(centered.firstLineWidth, 10)
        XCTAssertEqual(Layout.reusing(centered, label, width: 100, alignment: .center).numberOfLines, 1)
    }

    func testWrapBeforeTruncationTakesTheColorAtTheWordBreak() throws {
        typealias Label = LoomCoreTextBackend.Label
        let label = Label(spans: [.init("ab ", font: font, color: .white), .init("cdefg", font: font, color: .black)])
        func token(_ wrap: Bool) throws -> LoomColor? {
            let shape = try XCTUnwrap(LoomCoreTextBackend.stacked(label.bridged, width: 50, lineLimit: 1, alignment: .leading, truncation: .end, mode: .standard, wrapsBeforeTruncating: wrap))
            XCTAssertTrue(shape.truncated)
            return shape.lines.first?.glyphs.first(where: { $0.isToken })?.style.color
        }
        XCTAssertEqual(try token(false), .black)
        XCTAssertEqual(try token(true), .white)
    }

    func testALabelWrapsAndItsEmbeddedGlyphsAreHidden() {
        let label = LoomCoreTextBackend.Label("aaaa bbbb cccc", font: font, color: .black)
        let hidden = NSRange(location: 5, length: 4)
        let paragraph = TextSystem.AttributedParagraph(label, embeddedRanges: [hidden])
        XCTAssertEqual(paragraph.label.foreground(at: 5), LoomColor.clear)
        XCTAssertEqual(paragraph.label.foreground(at: 0), LoomColor.black)
        let shape = paragraph.shape(width: 95)
        XCTAssertEqual(shape.lines.count, 2)
        XCTAssertEqual(shape.embeddedItems.map(\.range), [hidden])
        XCTAssertEqual(shape.embeddedItems.first?.rect.width, 44)
        XCTAssertEqual(paragraph.shape(width: 1000).lines.count, 1)
        var options = LoomParagraphOptions()
        options.penFlush = 0.5
        let natural = paragraph.shape(width: 1000, options: options)
        options.fillsWidth = true
        let filled = paragraph.shape(width: 1000, options: options)
        XCTAssertEqual(filled.size.width, 1000)
        XCTAssertEqual(filled.embeddedItems.map(\.rect), natural.embeddedItems.map(\.rect))
    }

    func testDecorationsAreSeenAndTheStrikeIsTakenOut() {
        var struck = LoomCoreTextBackend.Label.Span("old", font: font, color: .black)
        struck.strikethrough = true
        let label = LoomCoreTextBackend.Label(spans: [struck, .init(" new", font: font, underline: true)])
        XCTAssertTrue(label.decorationFlags.strikethrough && label.decorationFlags.underline)
        XCTAssertFalse(label.removingStrikethrough().decorationFlags.strikethrough)
        XCTAssertTrue(label.removingStrikethrough().decorationFlags.underline)
    }

    func testAQuoteKeepsItsBlockItsInkAndItsEmoji() throws {
        let string = "before\nquoted\nx"
        var quoted = LoomRun(location: 7, length: 6), emoji = LoomRun(location: 14, length: 1)
        quoted.quote = LoomQuote(id: "q", color: .token("accent"))
        emoji.emoji = "7"
        let spans = LoomParsedSpans(LoomRichText(string: string, runs: [quoted, emoji]))
        let faces = LoomCoreTextBackend.NativeFaces(bold: font, italic: font, boldItalic: font, mono: font, inks: ["accent": .white])
        let paragraph = try XCTUnwrap(LoomCoreTextBackend.quotedParagraph(spans, font: font, ink: .black, faces: faces, headerFont: font))
        XCTAssertEqual(paragraph.quotes.map(\.main), [LoomColor.white])
        XCTAssertEqual(paragraph.emojis.map(\.id), ["7"])
        XCTAssertEqual(paragraph.label.foreground(at: 0), LoomColor.black)
        let shape = paragraph.paragraph.shape(width: 300)
        XCTAssertEqual(shape.blocks.count, 1)
        XCTAssertEqual(shape.lines.count, 3)
    }

    func testARequestIsLaidOutWithItsLinksEmojiAndLimit() throws {
        var link = LoomRun(location: 0, length: 4), emoji = LoomRun(location: 5, length: 1)
        link.link = "https://telegram.org"
        emoji.emoji = "7"
        let spans = LoomParsedSpans(LoomRichText(string: "link x and more words", runs: [link, emoji]))
        let faces = LoomCoreTextBackend.NativeFaces(bold: font, italic: font, boldItalic: font, mono: font)
        func layout(_ width: CGFloat, limit: Int = 0, mode: LoomTextLineMode = .compact) throws -> LoomCoreTextLayout {
            var request = LoomTextRequest(text: spans, font: FontSpec(size: 13), maxWidth: width, lineLimit: limit, alignment: .leading)
            request.lineMode = mode
            return try XCTUnwrap(LoomCoreTextBackend.shared.coreLayout(request, theme: .light, nativeFont: font, nativeInk: .black, nativeFaces: faces))
        }
        let whole = try layout(1000)
        XCTAssertEqual(whole.lineGeometry.map(\.range), [NSRange(location: 0, length: 21)])
        XCTAssertEqual(whole.host.links.map(\.target), ["https://telegram.org"])
        XCTAssertEqual(whole.host.emojis.map(\.id), ["7"])
        XCTAssertEqual(whole.offset(ofCharacter: 5)?.x, 50)
        XCTAssertEqual(whole.characterIndex(at: CGPoint(x: 52, y: 5)), 5)
        XCTAssertFalse(whole.truncated)
        let limited = try layout(100, limit: 1)
        XCTAssertTrue(limited.truncated && limited.lineGeometry.count == 1)
        XCTAssertGreaterThan(try layout(100, mode: .textView).lineGeometry.count, 1)
    }

    func testHostsMeasureTextThroughTheBackend() {
        LoomTextMetrics.setHostFonts { size, _ in .systemFont(ofSize: size) }
        defer { LoomTextMetrics.setHostFonts(nil) }
        let spec = FontSpec(size: 13)
        XCTAssertEqual(LoomTextMetrics.width("four ", font: spec), 50)
        XCTAssertEqual(LoomTextMetrics.width("four ", font: spec, trailingWhitespace: false), 40)
        XCTAssertEqual(LoomTextMetrics.width("", font: spec), 0)
        XCTAssertGreaterThan(LoomTextMetrics.lineHeight(spec), 0)
        XCTAssertGreaterThan(LoomTextMetrics.hostSize("four four four", font: spec, maxWidth: 60).height, LoomTextMetrics.hostSize("four", font: spec).height)
        let shaped = TextSystem.shapeSpans("four", font: spec, theme: .light, maxWidth: 100)
        XCTAssertEqual(shaped?.lines.count, 1)
    }

    func testAPictureIsCroppedToWholePixelsInsideItsBounds() throws {
        var pixels: [UInt8] = []
        for i: UInt8 in 0 ..< 15 { pixels += [i / 5 * 10 + i % 5, 0, 0, 255] }
        let image = try XCTUnwrap(LoomPixelImage(width: 4, height: 3, bytesPerRow: 20, pixels: pixels))
        let part = try XCTUnwrap(image.cropping(to: CGRect(x: 1, y: 1, width: 2, height: 9)))
        XCTAssertEqual([part.width, part.height, part.bytesPerRow], [2, 2, 8])
        XCTAssertEqual(stride(from: 0, to: 16, by: 4).map { part.pixels[$0] }, [11, 12, 21, 22])
        XCTAssertNil(image.cropping(to: CGRect(x: 4, y: 0, width: 2, height: 2)))
        XCTAssertNil(image.cropping(to: .null))
    }

    func testALabelBecomesRichText() {
        let bold = LoomFont.systemFont(ofSize: 15, weight: .semibold)
        let label = LoomCoreTextBackend.Label(spans: [.init("one ", font: font, color: LoomColor(red: 1, green: 0, blue: 0, alpha: 0.5)), .init("two", font: bold, color: .black)])
        let text = label.richText
        XCTAssertEqual(text.string, "one two")
        XCTAssertEqual(text.runs.map(\.location), [0, 4])
        XCTAssertEqual(text.runs.map(\.size), [13, 15])
        XCTAssertEqual(text.runs.map(\.weight), ["regular", "semibold"])
        XCTAssertEqual(text.runs.first?.color, .rgba(0xff000080))
    }
}
#endif
