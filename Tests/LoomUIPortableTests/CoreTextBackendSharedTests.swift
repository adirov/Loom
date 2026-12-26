import XCTest
@testable import LoomCore
@testable import LoomUI

final class CoreTextBackendSharedTests: XCTestCase {
    func testLabelLayoutReusesOnlyWhenEveryKeyMatchesAndReportsGeometry() throws {
        let font = LoomFont.systemFont(ofSize: 13)
        let label = LoomCoreTextBackend.Label("hello world example", font: font, color: .black)
        let other = LoomCoreTextBackend.Label("different text", font: font, color: .black)
        let end = LoomCoreTextBackend.truncation(.end)
        let middle = LoomCoreTextBackend.truncation(.middle)
        let first = LoomCoreTextBackend.LabelLayout(label, lineLimit: 1, truncation: end, width: 120, alignment: .leading)

        XCTAssertTrue(LoomCoreTextBackend.LabelLayout.reusing(first, label, lineLimit: 1, truncation: end, width: 120, alignment: .leading) === first)
        XCTAssertFalse(LoomCoreTextBackend.LabelLayout.reusing(nil, label, lineLimit: 1, truncation: end, width: 120, alignment: .leading) === first)
        XCTAssertFalse(LoomCoreTextBackend.LabelLayout.reusing(first, label, lineLimit: 2, truncation: end, width: 120, alignment: .leading) === first)
        XCTAssertFalse(LoomCoreTextBackend.LabelLayout.reusing(first, label, lineLimit: 1, truncation: middle, width: 120, alignment: .leading) === first)
        XCTAssertFalse(LoomCoreTextBackend.LabelLayout.reusing(first, label, lineLimit: 1, truncation: end, width: 121, alignment: .leading) === first)
        XCTAssertFalse(LoomCoreTextBackend.LabelLayout.reusing(first, label, lineLimit: 1, truncation: end, width: 120, alignment: .center) === first)
        XCTAssertFalse(LoomCoreTextBackend.LabelLayout.reusing(first, other, lineLimit: 1, truncation: end, width: 120, alignment: .leading) === first)

        XCTAssertEqual(first.numberOfLines, 1)
        let line = try XCTUnwrap(first.firstLine)
        XCTAssertEqual(first.firstLineWidth, line.frame.width)
        XCTAssertEqual(line.frame.width, ceil(LoomTypesetter.lineWidth(line.line)))
        XCTAssertGreaterThan(first.firstLineWidth, 0)

        let short = LoomCoreTextBackend.Label("hi", font: font, color: .black)
        let leading = LoomCoreTextBackend.LabelLayout(short, width: 200, alignment: .leading)
        let centered = LoomCoreTextBackend.LabelLayout(short, width: 200, alignment: .center)
        let shortLine = try XCTUnwrap(leading.firstLine?.line)
        XCTAssertEqual(leading.penOffset(shortLine, width: 200), 0, accuracy: 0.01)
        XCTAssertGreaterThan(centered.penOffset(shortLine, width: 200), 10)

        let empty = LoomCoreTextBackend.LabelLayout(.empty, width: 100)
        XCTAssertEqual(empty.numberOfLines, 0)
        XCTAssertNil(empty.firstLine)
        XCTAssertEqual(empty.firstLineWidth, 0)
        XCTAssertEqual(empty.size, .zero)
        XCTAssertEqual(empty.lineHeight, 0)
    }

    func testLabelSharedPropertiesSpansMarkdownAndSpanReplacement() throws {
        XCTAssertEqual(LoomCoreTextBackend.Label.empty.string, "")
        XCTAssertEqual(LoomCoreTextBackend.Label.empty.length, 0)
        XCTAssertNil(LoomCoreTextBackend.Label.empty.firstFont)
        XCTAssertNil(LoomCoreTextBackend.Label.empty.firstColor)

        let font = LoomFont.systemFont(ofSize: 13), bold = LoomFont.boldSystemFont(ofSize: 13)
        let label = LoomCoreTextBackend.Label("hello", font: font, color: .black)
        XCTAssertEqual(label.string, "hello")
        XCTAssertEqual(label.length, 5)
        XCTAssertEqual(label.bridged.string, "hello")
        XCTAssertNotNil(label.firstFont)
        XCTAssertEqual(label.firstColor, .black)

        XCTAssertNil(LoomCoreTextBackend.Label.spans(.list([]), font: FontSpec(size: 13), theme: .light))
        let spanned = try XCTUnwrap(LoomCoreTextBackend.Label.spans(.list([.record(["text": .string("hello")])]), font: FontSpec(size: 13), theme: .light))
        XCTAssertEqual(spanned.string, "hello")

        let marked = LoomCoreTextBackend.Label.markdown("a **b** [c](https://telegram.org)", font: font, boldFont: bold, color: .black, linkColor: .white)
        XCTAssertEqual(marked.string, "a b c")
        XCTAssertEqual(marked.bridged.attribute(.link, at: 4, effectiveRange: nil) as? String, "https://telegram.org")
        XCTAssertEqual(marked.firstColor, .black)
        XCTAssertEqual(marked.foreground(at: 4), .white)

        let span = LoomCoreTextBackend.Label.Span("old", font: font, color: .black, underline: true)
        let keptFont = span.replacingText("new")
        XCTAssertEqual(keptFont.text, "new")
        XCTAssertEqual(keptFont.font, font)
        XCTAssertTrue(keptFont.underline)
        let swappedFont = span.replacingText("bold", font: bold)
        XCTAssertEqual(swappedFont.text, "bold")
        XCTAssertEqual(swappedFont.font, bold)

        var struckSpan = LoomCoreTextBackend.Label.Span("cut", font: font, color: .black)
        struckSpan.strikethrough = true
        let struck = LoomCoreTextBackend.Label(spans: [struckSpan])
        XCTAssertNotNil(struck.bridged.attribute(.strikethroughStyle, at: 0, effectiveRange: nil))
        XCTAssertNil(struck.removingStrikethrough().bridged.attribute(.strikethroughStyle, at: 0, effectiveRange: nil))
    }

    func testCoreTextLayoutGeometryAndTruncationMapping() throws {
        XCTAssertEqual(LoomCoreTextBackend.truncation(0), LoomCoreTextBackend.truncation(.end))
        XCTAssertEqual(LoomCoreTextBackend.truncation(1), LoomCoreTextBackend.truncation(.middle))
        XCTAssertEqual(LoomCoreTextBackend.truncation(2), LoomCoreTextBackend.truncation(.start))
        XCTAssertEqual(LoomCoreTextBackend.truncation(99), LoomCoreTextBackend.truncation(.end))

        let request = LoomTextRequest(text: LoomParsedSpans(plain: "one two three four five"), font: FontSpec(size: 13), maxWidth: 60)
        let layout = try XCTUnwrap(LoomCoreTextBackend.shared.coreLayout(request, theme: .light))
        XCTAssertGreaterThan(layout.size.width, 0)
        XCTAssertGreaterThan(layout.size.height, 0)
        XCTAssertGreaterThan(layout.lineHeight, 0)
        XCTAssertGreaterThanOrEqual(layout.lineGeometry.count, 2)

        let firstOrigin = layout.lineGeometry[0].origin
        let secondOrigin = layout.lineGeometry[1].origin
        let hitFirst = try XCTUnwrap(layout.characterIndex(at: CGPoint(x: firstOrigin.x + 4, y: firstOrigin.y)))
        let hitSecond = try XCTUnwrap(layout.characterIndex(at: CGPoint(x: secondOrigin.x + 4, y: secondOrigin.y)))
        XCTAssertLessThan(hitFirst, hitSecond)

        let startOffset = try XCTUnwrap(layout.offset(ofCharacter: 0))
        XCTAssertEqual(startOffset.y, firstOrigin.y, accuracy: 0.01)
        XCTAssertNotNil(layout.offset(ofCharacter: layout.host.string.length))
        XCTAssertNil(layout.offset(ofCharacter: -1))
        XCTAssertNil(layout.offset(ofCharacter: layout.host.string.length + 1))
    }

    func testBackendCachesLayoutsAndWidthsAndInvalidatesOnHostChanges() throws {
        let previousShaper = LoomTextShapers.current
        addTeardownBlock {
            LoomTextShapers.current = previousShaper
            LoomTextMetrics.setHostFonts(nil)
        }

        let backend = LoomCoreTextBackend(layoutLimit: 2, costLimit: 1024 * 1024, widthLimit: 8)
        let firstRequest = LoomTextRequest(text: LoomParsedSpans(plain: "cached layout text"), font: FontSpec(size: 13), maxWidth: 160)
        let secondRequest = LoomTextRequest(text: LoomParsedSpans(plain: "second layout text"), font: FontSpec(size: 13), maxWidth: 160)
        let thirdRequest = LoomTextRequest(text: LoomParsedSpans(plain: "third layout text"), font: FontSpec(size: 13), maxWidth: 160)

        XCTAssertEqual(backend.shapedCount, 0)
        XCTAssertEqual(backend.cachedLayouts, 0)

        let first = try XCTUnwrap(backend.coreLayout(firstRequest, theme: .light))
        let hit = try XCTUnwrap(backend.coreLayout(firstRequest, theme: .light))
        XCTAssertTrue(first === hit)
        XCTAssertEqual(backend.shapedCount, 1)
        XCTAssertEqual(backend.cachedLayouts, 1)

        _ = try XCTUnwrap(backend.coreLayout(secondRequest, theme: .light))
        _ = try XCTUnwrap(backend.coreLayout(thirdRequest, theme: .light))
        XCTAssertEqual(backend.shapedCount, 3)
        let promoted = try XCTUnwrap(backend.coreLayout(firstRequest, theme: .light))
        XCTAssertTrue(first === promoted)
        XCTAssertEqual(backend.shapedCount, 3)

        XCTAssertEqual(backend.width("", font: FontSpec(size: 13), trailingWhitespace: false, palette: LoomTheme.light), 0)
        let tight = backend.width("hello   ", font: FontSpec(size: 13), trailingWhitespace: false, palette: LoomTheme.light)
        let padded = backend.width("hello   ", font: FontSpec(size: 13), trailingWhitespace: true, palette: LoomTheme.light)
        XCTAssertGreaterThan(tight, 0)
        XCTAssertGreaterThan(padded, tight)
        XCTAssertEqual(backend.width("hello   ", font: FontSpec(size: 13), trailingWhitespace: false, palette: LoomTheme.light), tight)

        backend.removeAll()
        XCTAssertEqual(backend.cachedLayouts, 0)
        let rebuilt = try XCTUnwrap(backend.coreLayout(firstRequest, theme: .light))
        XCTAssertFalse(first === rebuilt)
        XCTAssertEqual(backend.shapedCount, 4)

        LoomTextMetrics.setHostFonts { size, weight in LoomFont.systemFont(ofSize: size + 2, weight: weight) }
        let afterFontChange = try XCTUnwrap(backend.coreLayout(firstRequest, theme: .light))
        XCTAssertFalse(rebuilt === afterFontChange)
        XCTAssertEqual(backend.shapedCount, 5)

        LoomTextShapers.current = LoomEstimatedTextShaper()
        let afterShaperChange = try XCTUnwrap(backend.coreLayout(firstRequest, theme: .light))
        XCTAssertFalse(afterFontChange === afterShaperChange)
        XCTAssertEqual(backend.shapedCount, 6)
    }

    func testLabelFittingNeverOverflowsAndPreservesTailAttributes() throws {
        let regular = LoomFont.systemFont(ofSize: 13)
        let large = LoomFont.systemFont(ofSize: 22)
        let wide = LoomCoreTextBackend.Label("WWWWWW", font: large, color: .black)
        let ellipsisWidth = LoomCoreTextBackend.line("\u{2026}", font: large).metrics.width
        let firstClusterWidth = LoomCoreTextBackend.line("W", font: large).metrics.width
        let tightWidth = ellipsisWidth + min(1, firstClusterWidth * 0.25)
        let tightFit = wide.fitting(width: tightWidth)
        XCTAssertTrue(tightFit.truncated)
        XCTAssertEqual(tightFit.label.string, "\u{2026}")
        XCTAssertLessThanOrEqual(tightFit.label.line.metrics.width, tightWidth)

        let multi = LoomCoreTextBackend.Label(spans: [.init("Cafe\u{301} \u{1F423} hello", font: regular, color: .black), .init(" end", font: large, color: .white)])
        let whole = multi.fitting(width: multi.line.metrics.width)
        XCTAssertFalse(whole.truncated)
        XCTAssertEqual(whole.label, multi)
        for width in stride(from: CGFloat(16), to: multi.line.metrics.width, by: 7) {
            let cut = multi.fitting(width: width)
            XCTAssertTrue(cut.truncated)
            XCTAssertTrue(cut.label.string.hasSuffix("\u{2026}"))
            XCTAssertTrue(multi.string.hasPrefix(cut.label.string.dropLast()))
            XCTAssertLessThanOrEqual(cut.label.line.metrics.width, width + 0.01)
            let tailFont = try XCTUnwrap(LoomFont.attribute(cut.label.bridged.attribute(.font, at: cut.label.length - 1, effectiveRange: nil)))
            XCTAssertEqual(tailFont.pointSize, 22, accuracy: 0.01)
        }
        XCTAssertFalse(LoomCoreTextBackend.Label.empty.fitting(width: 40).truncated)
        XCTAssertTrue(wide.fitting(width: 0).truncated)
        XCTAssertEqual(wide.fitting(width: 0).label, wide)
    }

    func testSpanTextMarkdownLinksLabelHelpersAndSvgFormatting() throws {
        let regular = LoomFont.systemFont(ofSize: 13)
        let bold = LoomFont.boldSystemFont(ofSize: 13)
        let spanText = LoomCoreTextBackend.Label.SpanText(
            markdownLinks: "visit [Loom](https://loom.test) now",
            body: (font: regular, color: .black),
            link: (font: bold, color: .white),
            alignment: .center,
            substitute: { $0.uppercased() },
            linkValue: { "url:" + $0 }
        )
        let label = spanText.label
        XCTAssertEqual(label.string, "VISIT LOOM NOW")
        XCTAssertEqual(label.foreground(at: 0), .black)
        XCTAssertEqual(label.foreground(at: 6), .white)
        XCTAssertEqual(label.bridged.attribute(.link, at: 6, effectiveRange: nil) as? String, "url:https://loom.test")
        XCTAssertNil(label.foreground(at: -1))
        XCTAssertNil(label.foreground(at: label.length))

        let recolored = label.replacingForeground(.white)
        XCTAssertEqual(recolored.foreground(at: 0), .white)
        let hidden = label.hidingGlyphs(in: [NSRange(location: 0, length: 5)])
        XCTAssertEqual(hidden.foreground(at: 0), .clear)
        XCTAssertEqual(hidden.foreground(at: 6), .white)

        let lines = LoomCoreTextBackend.Label("A1\n\u{00E9}9", font: regular, color: .black)
        XCTAssertTrue(lines.startsWithLetter(at: 0))
        XCTAssertFalse(lines.startsWithLetter(at: 1))
        XCTAssertTrue(lines.startsWithLetter(at: 3))
        XCTAssertFalse(lines.startsWithLetter(at: 4))
        XCTAssertFalse(lines.startsWithLetter(at: lines.length))
        XCTAssertEqual(lines.paragraphStart(at: 0), 0)
        XCTAssertEqual(lines.paragraphStart(at: 4), 3)

        let previousShaper = LoomTextShapers.current
        addTeardownBlock {
            LoomTextShapers.current = previousShaper
            LoomTextMetrics.setHostFonts(nil)
        }
        let before = LoomTextMetrics.lineFrames("one two", font: FontSpec(size: 13), width: 120)
        XCTAssertEqual(LoomTextMetrics.lineFrames("one two", font: FontSpec(size: 13), width: 120), before)
        LoomTextMetrics.setHostFonts { size, weight in LoomFont.systemFont(ofSize: size * 2, weight: weight) }
        let after = LoomTextMetrics.lineFrames("one two", font: FontSpec(size: 13), width: 120)
        XCTAssertGreaterThan(try XCTUnwrap(after.first?.height), try XCTUnwrap(before.first?.height))

        XCTAssertEqual(LoomSelectionShape.svgPoint(CGPoint(x: 10, y: -0.001), offset: .zero), "10 0")
        XCTAssertEqual(LoomSelectionShape.svgPoint(CGPoint(x: 3.25, y: 7.5), offset: CGPoint(x: 1, y: 2.5)), "4.25 10")
        XCTAssertEqual(LoomSelectionShape.svgCommand("C", [CGPoint(x: 1, y: 2), CGPoint(x: 3.5, y: 4)], offset: .zero), "C1 2 3.50 4")
    }

    func testSharedRequestBaselineTextViewEmojiAndSingleLineToken() throws {
        let backend = LoomCoreTextBackend()
        if let serif = LoomFont.named("Georgia", size: 14) {
            var request = LoomTextRequest("Today", font: FontSpec(size: 14), maxWidth: 200, lineLimit: 1, alignment: .leading)
            let aligned = try XCTUnwrap(backend.coreLayout(request, theme: .light, nativeFont: serif))
            request.alignsToSystemBaseline = false
            let unaligned = try XCTUnwrap(backend.coreLayout(request, theme: .light, nativeFont: serif))
            let lift = LoomTextBaseline.lift(serif, lineHeight: aligned.lineHeight, spacing: LoomTextBaseline.spacing(lineHeight: aligned.lineHeight))
            XCTAssertEqual((aligned.host.origins.first?.y ?? 0) - (unaligned.host.origins.first?.y ?? 0), lift, accuracy: 0.01)
        }
        var emoji = LoomRun(location: 3, length: 2)
        emoji.emoji = "7"
        var textView = LoomTextRequest(LoomRichText(string: "hi 🙂 end", runs: [emoji]), font: FontSpec(size: 13), maxWidth: 200)
        textView.lineMode = .textView
        let shaped = try XCTUnwrap(backend.coreLayout(textView, theme: .light))
        XCTAssertTrue(try XCTUnwrap(shaped.paragraph).embeddedItems.isEmpty)
        XCTAssertEqual(shaped.host.emojis.map(\.id), ["7"])
        var single = LoomTextRequest("one two three four five", font: FontSpec(size: 13), maxWidth: 40, lineLimit: 1)
        single.lineMode = .singleLine
        let cut = try XCTUnwrap(backend.coreLayout(single, theme: .light))
        XCTAssertTrue(cut.truncated && cut.host.lines[0].directionRuns.contains(where: \.isToken))
    }
}
