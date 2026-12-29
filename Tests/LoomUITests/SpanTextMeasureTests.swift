import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class SpanTextMeasureTests: XCTestCase {
    private let source = """
    import text
    state width = 180
    state spans = []
    state font = ["style": "probe", "rendered": true]
    func measured() = text.measure(spans, font, width)
    VStack(alignment: .leading) {
        Text(spans: spans).font("probe").frame(maxWidth: width).id("rendered")
        Text(join([fixed(measured()[0], 3), fixed(measured()[1], 3), str(measured()[2])], " ")).id("measured")
    }
    """

    private let quote: Value = .record(["id": .string("q1"), "color": .string("accent"), "space": .double(6)])

    private var cases: [(String, [Value])] {
        [
            ("emoji", [
                .record(["text": .string("Inline "), "size": .double(13)]),
                .record(["text": .string("🤡"), "emoji": .string("emoji:1"), "size": .double(13)]),
                .record(["text": .string(" custom emoji between words that wrap onto a second line"), "size": .double(13)]),
            ]),
            ("italic", [
                .record(["text": .string("Plain then "), "size": .double(13)]),
                .record(["text": .string("an italic stretch that is long enough to wrap"), "italic": .bool(true), "size": .double(13), "weight": .string("medium")]),
            ]),
            ("quote", [
                .record(["text": .string("Before the quote\n"), "size": .double(13)]),
                .record(["text": .string("A quoted passage that runs across more than one line of the box"), "quote": quote, "size": .double(13)]),
                .record(["text": .string("\nAfter"), "size": .double(13)]),
            ]),
            ("spoiler", [
                .record(["text": .string("Visible "), "size": .double(13)]),
                .record(["text": .string("hidden spoiler words"), "spoiler": .bool(true), "size": .double(13)]),
                .record(["text": .string(" and the rest of a sentence"), "size": .double(13)]),
            ]),
            ("mixed", [
                .record(["text": .string("Large lead "), "size": .double(20)]),
                .record(["text": .string("🤡"), "emoji": .string("emoji:2"), "size": .double(13)]),
                .record(["text": .string(" quoted"), "quote": quote, "italic": .bool(true), "size": .double(13)]),
                .record(["text": .string(" secret"), "spoiler": .bool(true), "size": .double(13)]),
            ]),
        ]
    }

    private func theme() throws -> LoomTheme {
        var theme = LoomTheme.light
        theme.nativeFonts["probe"] = try XCTUnwrap(NSFont(name: "Georgia", size: 14))
        return theme
    }

    private func mount(_ spans: [Value], width: Double, theme: LoomTheme) throws -> LoomView {
        let document = try Document(data: LoomCompiler.compile(source, trust: .app).encoded())
        let view = LoomView(document: document, context: LoomUIContext(theme: theme, localize: { $0 }), initialState: ["spans": .list(spans), "width": .double(width)],
                            frame: NSRect(x: 0, y: 0, width: 1200, height: 400), trust: .app, rendersInitially: false)
        view.shapesOffMain = false
        view.updateNow()
        return view
    }

    private func measured(_ view: LoomView) throws -> [Double] {
        let text = try XCTUnwrap(view.element(id: "measured")?.style.text)
        return try text.split(separator: " ").map { try XCTUnwrap(Double($0)) }
    }

    private func rendered(_ view: LoomView) throws -> TextBox {
        let element = try XCTUnwrap(view.element(id: "rendered"))
        return try XCTUnwrap(view.textBox(element))
    }

    func testShapedSpansKeepNumericAndPlainItems() throws {
        let spans: [Value] = [.record(["text": .int(12)]), .string(" files")]
        XCTAssertEqual(LoomTextMeasure.attributed(spans, font: .int(13))?.string, "12 files")
        let small = try theme()
        var large = small
        large.nativeFonts["probe"] = try XCTUnwrap(NSFont(name: "Georgia", size: 28))
        let widths = [small, large].map { theme in
            LoomTextMeasure.measure(.list([.string("files")]), font: .record(["style": "probe"]), maxWidth: nil, lineLimit: nil, fonts: ContextEnvironmentFonts(theme: theme))[0]
        }
        XCTAssertGreaterThan(widths[1], widths[0] * 1.5)
    }

    func testSpanMeasureEqualsTheRenderedBoxForEmojiItalicQuoteAndSpoiler() throws {
        let theme = try theme()
        for (name, spans) in cases {
            for width in [180.0, 260.5, 1000] {
                let view = try mount(spans, width: width, theme: theme)
                let box = try rendered(view)
                let size = try measured(view)
                XCTAssertEqual(size[0], Double(box.size.width), accuracy: 0.001, "\(name) @\(width)")
                XCTAssertEqual(size[1], Double(box.size.height), accuracy: 0.001, "\(name) @\(width)")
                XCTAssertEqual(Int(size[2]), box.lines.count, "\(name) @\(width)")
                XCTAssertGreaterThan(size[1], 0, name)
            }
        }
    }

    func testQuotesAndABaseFontDifferFromAttributedStringShaping() throws {
        let theme = try theme()
        let spans = cases.first { $0.0 == "quote" }!.1
        let view = try mount(spans, width: 180, theme: theme)
        let box = try rendered(view)
        let shaped = LoomTextMeasure.measure(.list(spans), font: .record(["style": "probe"]), maxWidth: .double(180), lineLimit: nil, fonts: nil)
        XCTAssertNotEqual(shaped[1], Double(box.size.height), "attributed-string shaping ignores the quote insets and the base font, so the renderer path is what keeps measure and drawing equal")
        XCTAssertEqual(try measured(view)[1], Double(box.size.height), accuracy: 0.001)
    }

    func testSpansWithoutRenderedKeepTheLineHeightOfTheirFirstFont() throws {
        let theme = try theme()
        let spans: [Value] = [.record(["text": .string("5"), "size": .double(16), "weight": .string("medium")]), .record(["text": .string(" / 100"), "size": .double(14)])]
        let view = try mount(spans, width: 180, theme: theme)
        for font in [Value.int(13), .record(["size": .double(13)])] {
            view.runtime.set("font", font)
            view.updateNow()
            let shaped = LoomTextMeasure.measure(.list(spans), font: font, maxWidth: .double(180), lineLimit: nil)
            let size = try measured(view)
            XCTAssertEqual(size[1], shaped[1], accuracy: 0.001)
            XCTAssertEqual(size[1], 20, accuracy: 0.001)
        }
        view.runtime.set("font", .record(["size": .double(13), "rendered": .bool(true)]))
        view.updateNow()
        XCTAssertNotEqual(try measured(view)[1], 20, accuracy: 0.001)
    }

    func testEmptySpansAndNamedFontsKeepTheAttributedStringResult() throws {
        let theme = try theme()
        let view = try mount([], width: 180, theme: theme)
        XCTAssertEqual(try measured(view), [0, 0, 0])
        XCTAssertNil(LoomTextMeasure.rendererStyle(.record(["name": .string("Georgia")])))
        XCTAssertNil(LoomTextMeasure.rendererStyle(.null))
        let style = try XCTUnwrap(LoomTextMeasure.rendererStyle(.record(["style": .string("body"), "weight": .string("medium"), "kern": .double(0.5), "truncation": .string("middle")])))
        XCTAssertEqual(style.font.style, "body")
        XCTAssertEqual(style.font.weight, "medium")
        XCTAssertEqual(style.kerning, 0.5)
        XCTAssertEqual(style.truncation, 1)
        XCTAssertEqual(LoomTextMeasure.rendererStyle(.int(11))?.font.size, 11)
    }
    private func runFonts(_ box: TextBox) -> [String: String] {
        var fonts: [String: String] = [:]
        let string = box.string as String? ?? ""
        let ns = string as NSString
        for line in box.lines {
            for run in CTLineGetGlyphRuns(line) as? [CTRun] ?? [] {
                let range = CTRunGetStringRange(run)
                guard range.location >= 0, range.location + range.length <= ns.length,
                      let font = (CTRunGetAttributes(run) as NSDictionary)[kCTFontAttributeName as String] else { continue }
                fonts[ns.substring(with: NSRange(location: range.location, length: range.length))] = CTFontCopyPostScriptName(font as! CTFont) as String
            }
        }
        return fonts
    }

    func testSpanStyleDrawsAndMeasuresTheThemesNativeFaceOfEachRun() throws {
        var theme = try theme()
        theme.nativeFonts["probe.italic"] = try XCTUnwrap(NSFont(name: "Palatino-Italic", size: 14))
        theme.nativeFonts["probe.bold"] = try XCTUnwrap(NSFont(name: "Georgia-Bold", size: 14))
        theme.nativeFonts["probe.mono"] = try XCTUnwrap(NSFont(name: "Menlo-Regular", size: 14))
        let spans: [Value] = [
            .record(["text": .string("plain "), "style": .string("probe")]),
            .record(["text": .string("slanted "), "style": .string("probe.italic"), "italic": .bool(true)]),
            .record(["text": .string("heavy "), "style": .string("probe"), "weight": .string("bold")]),
            .record(["text": .string("code "), "style": .string("probe.mono"), "mono": .bool(true)]),
            .record(["text": .string("unknown"), "style": .string("missing"), "italic": .bool(true)]),
        ]
        for width in [120.0, 1000] {
            let view = try mount(spans, width: width, theme: theme)
            let box = try rendered(view)
            let fonts = runFonts(box)
            XCTAssertEqual(fonts["slanted "], "Palatino-Italic", "a styled run takes the native face and no italic trait on top")
            XCTAssertEqual(fonts["heavy "], "Georgia-Bold", "a styled run with a weight takes the style.weight variant")
            XCTAssertEqual(fonts["code "], "Menlo-Regular", "a styled mono run keeps the native face instead of the system monospaced font")
            if width == 1000 {
                XCTAssertEqual(fonts["plain "], "Georgia")
                XCTAssertEqual(fonts["unknown"], "Georgia-Italic", "an unknown style falls back to the element font with the run's traits")
            }
            let size = try measured(view)
            XCTAssertEqual(size[0], Double(box.size.width), accuracy: 0.001)
            XCTAssertEqual(size[1], Double(box.size.height), accuracy: 0.001)
            let shaped = LoomTextMeasure.measure(.list(spans), font: .record(["style": "probe"]), maxWidth: .double(width), lineLimit: nil, fonts: ContextEnvironmentFonts(theme: theme))
            XCTAssertEqual(shaped[2], size[2], "the attributed-string fallback resolves span styles through the same fonts")
        }
    }

    func testMeasuredSpansAndTheirTextShareOneShapedBox() throws {
        let theme = try theme()
        let spans: [Value] = [
            .record(["text": .string("Reply header "), "style": .string("probe"), "weight": .string("medium")]),
            .record(["text": .string("and its message"), "style": .string("probe")]),
        ]
        let view = try mount(spans, width: 400, theme: theme)
        let box = try rendered(view)
        XCTAssertEqual(view.textShapings, 2, "the span list is shaped once for text.measure and the rendered Text, plus the label that prints the size")
        XCTAssertGreaterThan(view.textSystem.hits, 0)
        XCTAssertEqual(try measured(view)[0], Double(box.size.width), accuracy: 0.001)
        let before = view.textSystem.hits
        view.runtime.set("width", .double(390))
        view.updateNow()
        XCTAssertGreaterThan(view.textSystem.hits, before, "a new width that still fits reuses the same box for both")
    }
}

private final class ContextEnvironmentFonts: LoomTextFontProvider {
    let theme: LoomTheme
    init(theme: LoomTheme) { self.theme = theme }
    func loomTextFont(style: String, weight: String?, size: CGFloat?) -> LoomFont? {
        theme.font(FontSpec(style: style, size: size, weight: weight))
    }
}
