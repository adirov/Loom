import AppKit
import CoreText
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class HostSpansTests: HostTextTestCase {
    func testLineFramesFollowParagraphTruncationAndBaseline() throws {
        for size in [13, 17] {
            let font = FontSpec(size: CGFloat(size), weight: "regular")
            for width in [24, 80, 240, 80] {
                for text in ["🤡 General\nUser: 🐣", "כותרת\nטקסט", "A\tB", "News   ", "東京"] {
                    let frames = LoomTextMetrics.lineFrames(text, font: font, width: CGFloat(width), lineLimit: 2)
                    let expected = frames.map { Value.record(["y": .double($0.minY), "width": .double($0.width), "height": .double($0.height), "rtl": .bool(text.hasPrefix("כ"))]) }
                    for source in [Value.string(text), .list([.record(["text": .string(text)])])] {
                        XCTAssertEqual(LoomTextMeasure.frameValues(source, font: .int(size), maxWidth: .int(width), lineLimit: .int(2)), .list(expected))
                    }
                    let container = LoomTextMetrics.containerSize(text, font: font, width: CGFloat(width))
                    XCTAssertEqual(LoomTextMeasure.containerValue(text, font: .int(size), maxWidth: .int(width)), .list([.double(container.width), .double(container.height)]))
                }
            }
        }
    }

    private let samples = ["Alice", "🤡 Bob Smith", "Hello world ", " lead", "中文测试 群组", "Ünïcødé façade", "1", "99+",
                           "Pinned chat with a very long title that goes on and on past the edge", "a\u{0301}e\u{0308}", "👨‍👩‍👧‍👦 family",
                           "fi fl ffi", "Привет мир", "🇺🇸🇯🇵", "x  ", " "]

    private let specs: [(FontSpec, NSFont)] = [
        (FontSpec(size: 13, weight: "regular"), .systemFont(ofSize: 13, weight: .regular)),
        (FontSpec(size: 11, weight: "medium"), .systemFont(ofSize: 11, weight: .medium)),
        (FontSpec(size: 10, weight: "semibold"), .systemFont(ofSize: 10, weight: .semibold)),
        (FontSpec(size: 12), .systemFont(ofSize: 12)),
        (FontSpec(size: 14, weight: "medium"), .systemFont(ofSize: 14, weight: .medium)),
    ]

    func testWidthMatchesAttributedStringDrawingAndCoreTextLines() {
        for (spec, font) in specs {
            for text in samples {
                let attributed = NSAttributedString(string: text, attributes: [.font: font])
                let line = CTLineCreateWithAttributedString(attributed)
                let trimmed = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil) - CTLineGetTrailingWhitespaceWidth(line))
                XCTAssertEqual(LoomTextMetrics.width(text, font: spec), attributed.size().width, "\(text) \(font.pointSize)")
                XCTAssertEqual(LoomTextMetrics.width(text, font: spec, trailingWhitespace: false), trimmed, "\(text) \(font.pointSize)")
            }
            XCTAssertEqual(LoomTextMetrics.width("", font: spec), 0)
        }
    }

    func testDrawingContainerAndHostSizesMatchTheAppKitMeasurementsTheyReplace() {
        let rtl = ["مرحبا بالعالم ", "  اعل   ", "שלום עולם "]
        for (spec, font) in specs {
            for text in samples + rtl {
                let attributed = NSAttributedString(string: text, attributes: [.font: font])
                XCTAssertEqual(LoomTextMetrics.drawingSize(text, font: spec), attributed.size(), text)
                let storage = NSTextStorage(attributedString: attributed)
                let container = NSTextContainer(size: CGSize(width: CGFloat.greatestFiniteMagnitude, height: .greatestFiniteMagnitude))
                let manager = NSLayoutManager()
                manager.addTextContainer(container)
                storage.addLayoutManager(manager)
                manager.glyphRange(forBoundingRect: CGRect(origin: .zero, size: container.size), in: container)
                XCTAssertEqual(LoomTextMetrics.containerSize(text, font: spec), manager.usedRect(for: container).size, text)
                for (width, limit) in [(CGFloat.greatestFiniteMagnitude, nil), (60, 1), (0.5, 1), (0, 1)] as [(CGFloat, Int?)] {
                    let expected = TextSystem.shapeAttributedText(attributed, maxWidth: width, alignment: .natural, lineLimit: limit)?.size ?? .zero
                    XCTAssertEqual(LoomTextMetrics.hostSize(text, font: spec, maxWidth: width, lineLimit: limit), expected, text)
                }
            }
        }
    }

    func testSettingHostFontsMovesTheRevisionCachesKeyOn() {
        let before = LoomTextMetrics.fontsRevision
        LoomTextMetrics.setHostFonts { size, weight in .systemFont(ofSize: size, weight: weight) }
        XCTAssertEqual(LoomTextMetrics.fontsRevision, before + 1)
        LoomTextMetrics.setHostFonts(nil)
        XCTAssertEqual(LoomTextMetrics.fontsRevision, before + 2)
    }

    func testHostFontsResolveSizedSpecsAndStyledSpecsStayWithTheTheme() throws {
        let family = try XCTUnwrap(NSFont(name: "Menlo-Regular", size: 13))
        var requests: [(CGFloat, LoomFontWeight)] = []
        LoomTextMetrics.setHostFonts { size, weight in
            requests.append((size, weight))
            return NSFont(name: "Menlo-Regular", size: size) ?? .systemFont(ofSize: size)
        }
        defer { LoomTextMetrics.setHostFonts(nil) }
        let expected = NSAttributedString(string: "Family", attributes: [.font: family]).size().width
        XCTAssertEqual(LoomTextMetrics.width("Family", font: FontSpec(size: 13, weight: "semibold")), expected)
        XCTAssertEqual(requests.last?.0, 13)
        XCTAssertEqual(requests.last?.1, .semibold)
        let mono = NSAttributedString(string: "Family", attributes: [.font: LoomTheme.light.font(FontSpec(size: 13, monospaced: true))]).size().width
        XCTAssertEqual(LoomTextMetrics.width("Family", font: FontSpec(size: 13, monospaced: true)), mono)
        let styled = NSAttributedString(string: "Family", attributes: [.font: LoomTheme.light.font(FontSpec(style: "caption"))]).size().width
        XCTAssertEqual(LoomTextMetrics.width("Family", font: FontSpec(style: "caption")), styled)
        LoomTextMetrics.setHostFonts(nil)
        XCTAssertEqual(LoomTextMetrics.width("Family", font: FontSpec(size: 13, weight: "semibold")),
                       NSAttributedString(string: "Family", attributes: [.font: NSFont.systemFont(ofSize: 13, weight: .semibold)]).size().width)
    }

    func testThemeFontFamilyAndHostDigitsResolveSizedAndDigitMetrics() throws {
        let courier = try XCTUnwrap(NSFont(name: "Courier", size: 13))
        let courierBold = try XCTUnwrap(NSFont(name: "Courier-Bold", size: 13))
        var theme = LoomTheme.light
        theme.fontFamily = LoomFontFamily(
            id: "courier",
            font: { size, weight, _ in
                NSFont(name: weight.rawValue >= NSFont.Weight.semibold.rawValue ? "Courier-Bold" : "Courier", size: size) ?? .systemFont(ofSize: size)
            },
            digits: { size, _ in
                NSFont(name: "Menlo-Regular", size: size) ?? .systemFont(ofSize: size)
            }
        )
        XCTAssertEqual(LoomTextMetrics.font(FontSpec(size: 13, weight: "regular"), theme: theme).fontName, courier.fontName)
        XCTAssertEqual(LoomTextMetrics.font(FontSpec(size: 13, weight: "semibold"), theme: theme).fontName, courierBold.fontName)
        XCTAssertEqual(LoomTextMetrics.font(FontSpec(size: 13, digits: true), theme: theme).fontName, "Menlo-Regular")
        let expectedWidth = NSAttributedString(string: "12:34", attributes: [.font: try XCTUnwrap(NSFont(name: "Menlo-Regular", size: 13))]).size().width
        XCTAssertEqual(LoomCoreTextBackend.shared.width("12:34", font: FontSpec(size: 13, digits: true), trailingWhitespace: true, palette: theme), expectedWidth)

        LoomTextMetrics.setHostFonts(
            { size, _ in NSFont(name: "Courier", size: size) ?? .systemFont(ofSize: size) },
            digits: { size, _ in NSFont(name: "Menlo-Regular", size: size) ?? .systemFont(ofSize: size) }
        )
        defer { LoomTextMetrics.setHostFonts(nil) }
        XCTAssertEqual(LoomTextMetrics.font(FontSpec(size: 13, digits: true)).fontName, "Menlo-Regular")
        XCTAssertEqual(LoomTextMeasure.font(.record(["size": .int(13), "digits": .bool(true)])).fontName, "Menlo-Regular")
    }

    func testAppDesignDrawsAndMeasuresWithTheHostFamily() throws {
        LoomTextMetrics.setHostFonts { size, weight in
            NSFont(name: weight == .regular ? "Menlo-Regular" : "Menlo-Bold", size: size) ?? .systemFont(ofSize: size)
        }
        defer { LoomTextMetrics.setHostFonts(nil) }
        let app = FontSpec.designCode(.string("app"))
        XCTAssertEqual(FontSpec(size: 14, design: app).designName, "app")
        XCTAssertEqual(LoomTheme.light.font(FontSpec(size: 14, design: app)).fontName, "Menlo-Regular")
        XCTAssertEqual(LoomTheme.light.font(FontSpec(size: 14, weight: "bold", design: app)).fontName, "Menlo-Bold")
        XCTAssertEqual(LoomTheme.light.font(FontSpec(style: "caption", design: app)).fontName, "Menlo-Regular")
        XCTAssertEqual(LoomTheme.light.font(FontSpec(style: "caption", design: app)).pointSize, 11)
        XCTAssertEqual(LoomTextMetrics.width("Family", font: FontSpec(size: 14, design: app)),
                       NSAttributedString(string: "Family", attributes: [.font: try XCTUnwrap(NSFont(name: "Menlo-Regular", size: 14))]).size().width)
        LoomTextMetrics.setHostFonts(nil)
        XCTAssertEqual(LoomTheme.light.font(FontSpec(size: 14, design: app)), LoomFont.systemFont(ofSize: 14))
    }

    func testAppDesignTextLaysOutWithTheHostFamily() throws {
        LoomTextMetrics.setHostFonts { size, _ in NSFont(name: "Menlo-Regular", size: size) ?? .systemFont(ofSize: size) }
        defer { LoomTextMetrics.setHostFonts(nil) }
        let view = try rendered("VStack(alignment: .leading) { Text(\"Family\").font(size: 14).fontDesign(\"app\").id(\"t\") }", width: 300, height: 100)
        let width = try XCTUnwrap(view.element(id: "t")).frame.width
        XCTAssertEqual(width, ceil(NSAttributedString(string: "Family", attributes: [.font: try XCTUnwrap(NSFont(name: "Menlo-Regular", size: 14))]).size().width), accuracy: 1)
    }

    func testPrivateTextUsesSlotStyleWithoutPublishingContent() throws {
        let source = #"VStack { Media("secure").monospaced().kerning(1.5).frame(width: 180, height: 50).id("field") }.font(size: 18, weight: "medium").color(.text)"#
        let view = try rendered(source, width: 200, height: 60)
        let element = try XCTUnwrap(view.element(id: "field"))
        let font = LoomTheme.light.font(element.effectiveFont)
        let native = LoomCoreTextBackend.Label("private", font: font, kern: element.style.kerning)
        XCTAssertEqual(font.pointSize, 18)
        XCTAssertEqual(native.bridged.attribute(.kern, at: 0, effectiveRange: nil) as? CGFloat, 1.5)
        XCTAssertEqual(element.style.embedState, .null)
    }

    func testLineHeightsMatchTheFontTheyStandFor() {
        for (spec, font) in specs {
            XCTAssertEqual(LoomTextMetrics.lineHeight(spec), floor(CTFontGetAscent(font) + CTFontGetDescent(font)))
            XCTAssertEqual(LoomTextMetrics.singleLineHeight(spec), TextSystem.singleLineHeight(for: font))
        }
    }

    func testLineFramesMatchAttributedParagraphShapes() {
        for (spec, font) in specs {
            for text in samples + ["Topic title\n", "Line one\nLine two\nLine three"] {
                for width: CGFloat in [40, 120, 400] {
                    let attributed = NSAttributedString(string: text, attributes: [.font: font])
                    let expected = TextSystem.shapeAttributedParagraph(attributed, width: width, lineLimit: 2).lines.map(\.frame)
                    XCTAssertEqual(LoomTextMetrics.lineFrames(text, font: spec, width: width, lineLimit: 2), expected, "\(text) \(width)")
                }
            }
        }
    }

    func testStyledLineFramesMatchTheEquivalentAttributedString() {
        let text = "Bold then italic code"
        var bold = LoomRun(location: 0, length: 4)
        bold.weight = "semibold"
        var italic = LoomRun(location: 10, length: 6)
        italic.italic = true
        var sized = LoomRun(location: 17, length: 4)
        sized.size = 11
        let rich = LoomRichText(string: text, runs: [bold, italic, sized])
        let base = NSFont.systemFont(ofSize: 13)
        let attributed = NSMutableAttributedString(string: text, attributes: [.font: base])
        attributed.addAttribute(.font, value: NSFont.systemFont(ofSize: 13, weight: .semibold), range: NSRange(location: 0, length: 4))
        let descriptor = base.fontDescriptor.withSymbolicTraits(base.fontDescriptor.symbolicTraits.union(.italic))
        attributed.addAttribute(.font, value: NSFont(descriptor: descriptor, size: 13)!, range: NSRange(location: 10, length: 6))
        attributed.addAttribute(.font, value: NSFont.systemFont(ofSize: 11), range: NSRange(location: 17, length: 4))
        for width: CGFloat in [60, 300] {
            let expected = TextSystem.shapeAttributedParagraph(attributed, width: width, lineLimit: nil).lines.map(\.frame)
            XCTAssertEqual(LoomTextMetrics.lineFrames(rich, font: FontSpec(size: 13, weight: "regular"), width: width), expected)
        }
    }

    func testShapedSpansMatchTheAttributedLayoutAndResolveTokensThroughTheTheme() throws {
        let text = "Price 🤡 50 · open"
        let marker = (text as NSString).range(of: "🤡")
        let open = (text as NSString).range(of: "open")
        var accent = LoomRun(location: 0, length: 5)
        accent.color = .token("accent")
        var emoji = LoomRun(location: marker.location, length: marker.length)
        emoji.emoji = "star"
        var link = LoomRun(location: open.location, length: open.length)
        link.link = "open"
        let rich = LoomRichText(string: text, runs: [accent, emoji, link])
        let spec = FontSpec(size: 13, weight: "medium")

        for theme in [LoomTheme.light, LoomTheme.dark] {
            let layout = try XCTUnwrap(TextSystem.shapeSpans(rich, font: spec, color: .rgba(0x112233ff), theme: theme, maxWidth: 400))
            let font = NSFont.systemFont(ofSize: 13, weight: .medium)
            let attributed = NSMutableAttributedString(string: text, attributes: [.font: font, .foregroundColor: NSColor(cgColor: LoomTheme.rgb(0x112233))!])
            attributed.addAttribute(.foregroundColor, value: NSColor(cgColor: theme.color(.token("accent"), default: "text"))!, range: NSRange(location: 0, length: 5))
            attributed.addAttribute(.foregroundColor, value: NSColor.clear, range: marker)
            attributed.addAttribute(.foregroundColor, value: NSColor(cgColor: theme.color(.token("link"), default: "accent"))!, range: open)
            let expected = try XCTUnwrap(TextSystem.shapeAttributedText(attributed, maxWidth: 400, alignment: .natural))

            XCTAssertEqual(layout.size, expected.size)
            XCTAssertEqual(layout.origins, expected.origins)
            XCTAssertEqual(layout.lineHeight, expected.lineHeight)
            XCTAssertEqual(layout.lines.count, 1)
            XCTAssertEqual(layout.paletteIdentity, theme.identity)
            XCTAssertEqual(layout.emojis.map(\.id), ["star"])
            XCTAssertEqual(layout.emojis.first?.range, marker)
            XCTAssertEqual(layout.emojis.first?.rect, expected.embeddedRect(for: marker))
            XCTAssertEqual(layout.links.map(\.target), ["open"])
            XCTAssertEqual(layout.links.first?.range, open)

            let runs = CTLineGetGlyphRuns(layout.lines[0]) as! [CTRun]
            let inks = runs.compactMap { (CTRunGetAttributes($0) as NSDictionary)[NSAttributedString.Key.foregroundColor] as? NSColor }.map(\.cgColor)
            XCTAssertTrue(inks.contains(theme.color(.token("accent"), default: "text")))
            XCTAssertTrue(inks.contains(LoomTheme.rgb(0x112233)))
            XCTAssertEqual(CTLineGetTypographicBounds(layout.lines[0], nil, nil, nil), CTLineGetTypographicBounds(expected.lines[0], nil, nil, nil))
        }
        XCTAssertNotEqual(LoomTheme.light.color(.token("accent"), default: "text"), LoomTheme.dark.color(.token("accent"), default: "text"))
    }

    func testShapedSpansWrapAndTruncateLikeAttributedText() throws {
        let text = "A long caption that wraps over several lines and then gets cut at the end of the second line"
        let shaped = try XCTUnwrap(TextSystem.shapeSpans(text, font: FontSpec(size: 12), theme: .light, maxWidth: 120, alignment: .center, lineLimit: 2))
        let attributed = NSAttributedString(string: text, attributes: [.font: NSFont.systemFont(ofSize: 12), .foregroundColor: NSColor(cgColor: LoomTheme.light.color(nil, default: "text"))!])
        let expected = try XCTUnwrap(TextSystem.shapeAttributedText(attributed, maxWidth: 120, alignment: .center, lineLimit: 2))
        XCTAssertEqual(shaped.lines.count, 2)
        XCTAssertEqual(shaped.size, expected.size)
        XCTAssertEqual(shaped.origins, expected.origins)
    }

    func testUnsupportedSpanFeaturesFallBackToTheDocument() {
        var background = LoomRun(location: 0, length: 3)
        background.background = .token("accent")
        XCTAssertNil(TextSystem.shapeSpans(LoomRichText(string: "abc", runs: [background]), font: FontSpec(size: 13), theme: .light, maxWidth: 100))
        var spoiler = LoomRun(location: 0, length: 3)
        spoiler.spoiler = true
        XCTAssertNil(TextSystem.shapeSpans(LoomRichText(string: "abc", runs: [spoiler]), font: FontSpec(size: 13), theme: .light, maxWidth: 100))
        XCTAssertNil(TextSystem.shapeSpans("", font: FontSpec(size: 13), theme: .light, maxWidth: 100))
    }

    func testShapedSpansDrawThroughTheHostTextRegistry() throws {
        let layout = try XCTUnwrap(TextSystem.shapeSpans("Hosted caption", font: FontSpec(size: 13), color: .token("accent"), theme: .light, maxWidth: 200))
        let generation = LoomHostText.shared.register("spans/caption", layout)
        let source = """
        state message = []
        ZStack {
            Text(spans: message).font(size: 13).id("t")
        }
        """
        let view = LoomView(document: try LoomCompiler.compile(source), theme: .light,
                            initialState: ["message": LoomHostText.spans(id: "spans/caption", generation: generation, text: "Hosted caption")],
                            frame: NSRect(x: 0, y: 0, width: 300, height: 120), trust: .app, rendersInitially: false)
        view.updateNow()
        let box = try XCTUnwrap(view.element(id: "t").flatMap(view.textBox))
        XCTAssertEqual(box.size, layout.size)
        XCTAssertEqual(box.lines.count, 1)
        XCTAssertTrue(box.lines[0] === layout.lines[0])
    }

    func testPublishedSpansShapeLikeTheAttributedTextTheyReplace() throws {
        var theme = LoomTheme.light
        theme.colors["accentIcon"] = CGColor(red: 0.2, green: 0.5, blue: 0.9, alpha: 1)
        let registry = LoomHostText(limit: 4, keepsTextForRegistration: true)
        let cases: [(Value, FontSpec, NSAttributedString, Int?)] = [
            (.list([.record(["text": .string("@durov"), "weight": .string("medium"), "color": .string("accentIcon")])]), FontSpec(size: 13),
             NSAttributedString(string: "@durov", attributes: [.font: NSFont.systemFont(ofSize: 13, weight: .medium), .foregroundColor: NSColor(cgColor: theme.colors["accentIcon"]!)!]), 1),
            (.list([.string("Renews on May 5, 2027 and keeps a long description that wraps")]), FontSpec(size: 13),
             NSAttributedString(string: "Renews on May 5, 2027 and keeps a long description that wraps", attributes: [.font: NSFont.systemFont(ofSize: 13), .foregroundColor: NSColor(cgColor: theme.color(nil, default: "text"))!]), nil),
        ]
        for (index, (spans, font, attributed, lineLimit)) in cases.enumerated() {
            let id = "caption\(index)"
            let published = try XCTUnwrap(registry.publish(id, spans: spans, font: font, theme: theme, maxWidth: 120, lineLimit: lineLimit))
            let expected = try XCTUnwrap(TextSystem.shapeAttributedText(attributed, maxWidth: 120, alignment: .natural, lineLimit: lineLimit))
            let entry = try XCTUnwrap(registry.entry(id))
            XCTAssertEqual(published.size, expected.size)
            XCTAssertEqual(entry.layout.origins, expected.origins)
            XCTAssertEqual(entry.layout.lines.count, expected.lines.count)
            XCTAssertEqual(published.spans, LoomHostText.spans(id: id, generation: entry.generation, text: attributed.string))
            XCTAssertEqual(entry.layout.string as String, attributed.string)
            for (line, reference) in zip(entry.layout.lines, expected.lines) {
                XCTAssertEqual(CTLineGetGlyphCount(line), CTLineGetGlyphCount(reference))
                XCTAssertEqual(CTLineGetTypographicBounds(line, nil, nil, nil), CTLineGetTypographicBounds(reference, nil, nil, nil))
                let runs = CTLineGetGlyphRuns(line) as? [CTRun] ?? []
                let referenceRuns = CTLineGetGlyphRuns(reference) as? [CTRun] ?? []
                XCTAssertEqual(runs.count, referenceRuns.count)
                for (run, referenceRun) in zip(runs, referenceRuns) {
                    let attributes = CTRunGetAttributes(run) as? [NSAttributedString.Key: Any] ?? [:]
                    let referenceAttributes = CTRunGetAttributes(referenceRun) as? [NSAttributedString.Key: Any] ?? [:]
                    XCTAssertEqual((attributes[.font] as? NSFont)?.fontName, (referenceAttributes[.font] as? NSFont)?.fontName)
                    XCTAssertEqual((attributes[.font] as? NSFont)?.pointSize, (referenceAttributes[.font] as? NSFont)?.pointSize)
                    XCTAssertEqual((attributes[.foregroundColor] as? NSColor)?.cgColor.components, (referenceAttributes[.foregroundColor] as? NSColor)?.cgColor.components)
                }
            }
        }
        XCTAssertNil(registry.publish("caption0", spans: .list([]), font: FontSpec(size: 13), theme: theme, maxWidth: 120))
        XCTAssertNil(registry.entry("caption0"))
    }
    func testKernedSpansShapeLikeTheKernedAttributedTextTheyReplace() throws {
        let spans: Value = .list([.record(["text": .string("Xk7-p2Qa"), "kern": .double(1.5)])])
        let rich = LoomSpans.parse(spans)
        XCTAssertEqual(rich.runs.first?.kern, 1.5)
        XCTAssertEqual(LoomParsedSpans(rich).asValueList(), .list([.record(["text": .string("Xk7-p2Qa"), "kern": .double(1.5)])]))
        let spec = FontSpec(size: 18, weight: "medium", monospaced: true)
        let font = LoomTheme.light.font(spec)
        let attributed = NSAttributedString(string: "Xk7-p2Qa", attributes: [.font: font, .foregroundColor: NSColor(cgColor: LoomTheme.light.color(nil, default: "text"))!, .kern: 1.5])
        let expected = try XCTUnwrap(TextSystem.shapeAttributedText(attributed, maxWidth: 400, alignment: .leading, lineLimit: 1))
        let shaped = try XCTUnwrap(TextSystem.shapeSpans(rich, font: spec, theme: .light, maxWidth: 400, alignment: .leading, lineLimit: 1))
        XCTAssertEqual(shaped.size, expected.size)
        XCTAssertEqual(CTLineGetTypographicBounds(shaped.lines[0], nil, nil, nil), CTLineGetTypographicBounds(expected.lines[0], nil, nil, nil))
        let built = try XCTUnwrap(LoomCoreTextBackend.Label.spans(spans, font: spec, theme: .light)?.bridged)
        XCTAssertTrue(built.isEqual(to: attributed))
        XCTAssertNil(LoomCoreTextBackend.Label.spans(.list([]), font: spec, theme: .light))
        let plain = try XCTUnwrap(TextSystem.shapeSpans("Xk7-p2Qa", font: spec, theme: .light, maxWidth: 400, alignment: .leading, lineLimit: 1))
        XCTAssertEqual(shaped.size.width, plain.size.width + 1.5 * 8, accuracy: 1)

        let view = try rendered("""
        VStack(alignment: .leading) {
            Text(spans: [["text": "Xk7-p2Qa", "kern": 1.5]]).font(size: 18, weight: .medium).monospaced().id("spans")
            Text { Span("Xk7-p2Qa").kerning(1.5) }.font(size: 18, weight: .medium).monospaced().id("span")
            Text("Xk7-p2Qa").font(size: 18, weight: .medium).monospaced().kerning(1.5).id("text")
        }
        """, width: 400, height: 200)
        let reference = try XCTUnwrap(view.element(id: "text")).frame.size
        XCTAssertEqual(try XCTUnwrap(view.element(id: "spans")).frame.size, reference)
        XCTAssertEqual(try XCTUnwrap(view.element(id: "span")).frame.size, reference)
    }
}
