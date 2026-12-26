import XCTest
@testable import LoomCore
@testable import LoomCompiler
@testable import LoomUI

final class PortableTextTests: XCTestCase {
    private final class DirectionalShaper: LoomTextShaper {
        func clusters(of text: String, style: LoomClusterStyle) -> [LoomGlyphCluster] {
            let units = Array(text.utf16)
            return units.indices.map { index in
                let unit = units[index]
                let newline = unit == 0x0A || unit == 0x0D
                return LoomGlyphCluster(range: NSRange(location: index, length: 1), advance: newline ? 0 : 10 + style.kern)
            }
        }
    }

    private let font = LoomFont.systemFont(ofSize: 10)

    override func tearDown() { LoomTextShapers.reset() }

    private func text(_ string: String, kern: CGFloat = 0) -> LoomClusterText {
        LoomClusterText([.init(string, style: LoomClusterStyle(font: font, kern: kern))], shaper: PlainShaper())
    }

    func testWrapsAtWordsAndStacksBaselines() throws {
        let shape = try XCTUnwrap(LoomStackedLines(text("one two three"), maxWidth: 80))
        XCTAssertEqual(shape.lines.map(\.characterRange), [NSRange(location: 0, length: 8), NSRange(location: 8, length: 5)])
        XCTAssertEqual(shape.size.width, 70)
        XCTAssertFalse(shape.truncated)
        XCTAssertEqual(shape.origins[1].y - shape.origins[0].y, shape.size.height / 2)
        XCTAssertEqual(shape.origins.map(\.x), [0, 0])
    }

    func testAlignsLinesInsideTheWidestOne() throws {
        let centered = try XCTUnwrap(LoomStackedLines(text("one two three"), maxWidth: 80, alignment: .center))
        XCTAssertEqual(centered.origins.map(\.x), [0, 10])
        let trailing = try XCTUnwrap(LoomStackedLines(text("one two three"), maxWidth: 80, alignment: .trailing))
        XCTAssertEqual(trailing.origins.map(\.x), [0, 20])
    }

    func testNaturalAlignmentChecksAllRunsOnTheLastAllowedLine() throws {
        let text = LoomClusterText([.init("long line\naא", style: LoomClusterStyle(font: font))], shaper: LoomEstimatedTextShaper())
        let natural = try XCTUnwrap(LoomStackedLines(text, maxWidth: 200, alignment: .natural, lineLimit: 2))
        let last = try XCTUnwrap(natural.lines.last)
        XCTAssertFalse(last.startsRightToLeft)
        XCTAssertTrue(last.containsRightToLeft)
        XCTAssertGreaterThan(natural.origins.last?.x ?? 0, 0)
        let trailing = try XCTUnwrap(LoomStackedLines(text, maxWidth: 200, alignment: .naturalTrailing, lineLimit: 2))
        XCTAssertEqual(trailing.origins.last?.x, 0)
        let unlimited = try XCTUnwrap(LoomStackedLines(text, maxWidth: 200, alignment: .natural))
        XCTAssertEqual(unlimited.origins.last?.x, 0)
    }

    func testLineLimitAndSingleLineTruncate() throws {
        let limited = try XCTUnwrap(LoomStackedLines(text("one two three"), maxWidth: 80, lineLimit: 1))
        XCTAssertTrue(limited.truncated)
        XCTAssertEqual(limited.lines.count, 1)
        XCTAssertLessThanOrEqual(limited.size.width, 80)
        let single = try XCTUnwrap(LoomStackedLines(text("one two three"), maxWidth: 50, mode: .singleLine))
        XCTAssertTrue(single.truncated)
        XCTAssertLessThanOrEqual(single.size.width, 50)
        let fitting = try XCTUnwrap(LoomStackedLines(text("one"), maxWidth: 50, lineLimit: 1))
        XCTAssertFalse(fitting.truncated)
    }

    func testRejectsEmptyTextAndUnusableWidths() {
        XCTAssertNil(LoomStackedLines(text(""), maxWidth: 80))
        XCTAssertNil(LoomStackedLines(text("a"), maxWidth: 0))
        XCTAssertNil(LoomStackedLines(text("a"), maxWidth: .infinity))
    }

    func testHardBreaksKeepEveryCharacter() throws {
        let shape = try XCTUnwrap(LoomStackedLines(text("a\n\nb\n"), maxWidth: 80))
        XCTAssertEqual(shape.lines.reduce(0) { $0 + $1.characterRange.length }, 5)
        XCTAssertEqual(shape.lines.count, 3)
    }

    func testCompactMixedStylesFittedLastLineAndTokenStyle() throws {
        let red = LoomColor(red: 1, green: 0, blue: 0, alpha: 1), green = LoomColor(red: 0, green: 1, blue: 0, alpha: 1)
        let blue = LoomColor(red: 0, green: 0, blue: 1, alpha: 1), font12 = LoomFont.systemFont(ofSize: 12)
        let word = LoomClusterText([
            .init("aaaa ", style: LoomClusterStyle(font: font, color: red)),
            .init("bbbb ", style: LoomClusterStyle(font: font12, color: blue, kern: 2)),
            .init("cccc", style: LoomClusterStyle(font: font, color: green)),
        ], shaper: PlainShaper())
        let shape = try XCTUnwrap(LoomStackedLines(word, maxWidth: 80, lineLimit: 2, mode: .compact))
        XCTAssertEqual(shape.lines.count, 2)
        XCTAssertTrue(shape.truncated)
        XCTAssertEqual(shape.size.width, 60)
        let source = word.string as NSString
        func shown(_ line: LoomClusterLine) -> String {
            line.glyphs.map { $0.isToken ? "…" : source.substring(with: $0.range) }.joined()
        }
        XCTAssertEqual(shown(shape.lines[0]), "aaaa ")
        XCTAssertEqual(shown(shape.lines[1]), "bbbb…")
        XCTAssertEqual(shape.lines[1].metrics.width, 60)
        let token = try XCTUnwrap(shape.lines[1].glyphs.first(where: { $0.isToken }))
        XCTAssertEqual(token.style.font.pointSize, 12)
        XCTAssertEqual(token.style.color, blue)
        XCTAssertEqual(token.style.kern, 2)
    }

    func testCompactLastLineFitsExactlyWithoutTruncation() throws {
        let shape = try XCTUnwrap(LoomStackedLines(text("one two"), maxWidth: 70, lineLimit: 1, mode: .compact))
        XCTAssertFalse(shape.truncated)
        XCTAssertEqual(shape.lines.count, 1)
        XCTAssertEqual(shape.lines[0].characterRange, NSRange(location: 0, length: 7))
        XCTAssertNil(shape.lines[0].glyphs.first(where: { $0.isToken }))
        XCTAssertEqual(shape.size.width, 70)
    }

    func testCompactHardBreakFitsAcrossTheBreak() throws {
        let source = "ab\ncdef"
        let word = LoomClusterText([.init(source, style: LoomClusterStyle(font: font))], shaper: DirectionalShaper())
        let shape = try XCTUnwrap(LoomStackedLines(word, maxWidth: 40, lineLimit: 1, mode: .compact))
        XCTAssertTrue(shape.truncated)
        XCTAssertEqual(shape.lines.count, 1)
        XCTAssertEqual(shape.lines[0].characterRange, NSRange(location: 0, length: 7))
        XCTAssertEqual(shape.size.width, 40)
        let shown = shape.lines[0].glyphs.map { $0.isToken ? "…" : (source as NSString).substring(with: $0.range) }.joined()
        XCTAssertEqual(shown, "ab\nc…")
    }

    func testWrapsBeforeTruncatingChangesHardBreakLastLine() throws {
        let source = "ab\ncdefgh"
        let word = LoomClusterText([.init(source, style: LoomClusterStyle(font: font))], shaper: DirectionalShaper())
        func shown(_ line: LoomClusterLine) -> String {
            line.glyphs.map { $0.isToken ? "…" : (source as NSString).substring(with: $0.range) }.joined()
        }
        let direct = try XCTUnwrap(LoomStackedLines(word, maxWidth: 40, lineLimit: 1))
        XCTAssertTrue(direct.truncated)
        XCTAssertEqual(direct.size.width, 30)
        XCTAssertEqual(direct.lines[0].characterRange, NSRange(location: 0, length: 2))
        XCTAssertEqual(shown(direct.lines[0]), "ab…")
        let wrapped = try XCTUnwrap(LoomStackedLines(word, maxWidth: 40, lineLimit: 1, wrapsBeforeTruncating: true))
        XCTAssertTrue(wrapped.truncated)
        XCTAssertEqual(wrapped.size.width, 40)
        XCTAssertEqual(wrapped.lines[0].characterRange, NSRange(location: 0, length: 9))
        XCTAssertEqual(shown(wrapped.lines[0]), "ab\nc…")
        let short = try XCTUnwrap(LoomStackedLines(text("ab"), maxWidth: 40, lineLimit: 1, wrapsBeforeTruncating: true))
        XCTAssertFalse(short.truncated)
        XCTAssertEqual(short.lines[0].characterRange, NSRange(location: 0, length: 2))
    }

    func testNaturalFinalLineWithMixedRunsAlignsByAnyRightToLeftRun() throws {
        let first = "abcdefghijklmno\n", second = "abcdefghijklmnoשלום"
        let source = first + second
        let word = LoomClusterText([
            .init(first, style: LoomClusterStyle(font: font, kern: 1)),
            .init(second, style: LoomClusterStyle(font: font)),
        ], shaper: DirectionalShaper())
        let natural = try XCTUnwrap(LoomStackedLines(word, maxWidth: 165, alignment: .natural, lineLimit: 2))
        XCTAssertTrue(natural.truncated)
        XCTAssertEqual(natural.lines.count, 2)
        XCTAssertEqual(natural.size.width, 165)
        XCTAssertEqual(natural.lines[0].metrics.inkWidth, 165)
        XCTAssertEqual(natural.lines[1].metrics.inkWidth, 160)
        XCTAssertFalse(natural.lines[1].startsRightToLeft)
        XCTAssertTrue(natural.lines[1].containsRightToLeft)
        XCTAssertEqual(try XCTUnwrap(natural.lines[1].cut), 31..<35)
        let shown = natural.lines[1].glyphs.map { $0.isToken ? "…" : (source as NSString).substring(with: $0.range) }.joined()
        XCTAssertEqual(shown, "abcdefghijklmno…")
        XCTAssertEqual(natural.origins.map(\.x), [0, 5])
        let trailing = try XCTUnwrap(LoomStackedLines(word, maxWidth: 165, alignment: .naturalTrailing, lineLimit: 2))
        XCTAssertEqual(trailing.origins.map(\.x), [0, 0])
        let wrapped = try XCTUnwrap(LoomStackedLines(word, maxWidth: 165, alignment: .natural, lineLimit: 2, wrapsBeforeTruncating: true))
        XCTAssertEqual(wrapped.origins.map(\.x), [0, 0])
        let wrappedTrailing = try XCTUnwrap(LoomStackedLines(word, maxWidth: 165, alignment: .naturalTrailing, lineLimit: 2, wrapsBeforeTruncating: true))
        XCTAssertEqual(wrappedTrailing.origins.map(\.x), [0, 5])
        let compact = try XCTUnwrap(LoomStackedLines(word, maxWidth: 165, alignment: .natural, lineLimit: 2, mode: .compact))
        XCTAssertEqual(compact.origins.map(\.x), [0, 0])
    }

    func testEstimatedShaperCoversEveryUnitAndKnowsDirections() {
        let string = "Hi 👨‍👩‍👧 漢 שלום\n"
        let shaper = LoomEstimatedTextShaper(), clusters = shaper.clusters(of: string, style: LoomClusterStyle(font: font))
        XCTAssertEqual(clusters.reduce(0) { $0 + $1.range.length }, string.utf16.count)
        XCTAssertEqual(clusters.last?.advance, 0)
        XCTAssertEqual(shaper.readingParts(of: string).filter { $0.level == 1 }.map(\.end), [15, 16, 17, 18])
    }

    func testSingleLinePreservesTokenStyleBaselineLiftAndGlyphHit() throws {
        let blue = LoomColor(red: 0, green: 0, blue: 1, alpha: 1)
        let styled = LoomClusterText([.init("abcdef", style: LoomClusterStyle(font: font, color: blue, kern: 2, strikethrough: true, underline: true))], shaper: PlainShaper())
        let cut = try XCTUnwrap(LoomStackedLines(styled, maxWidth: 40, mode: .singleLine))
        let token = try XCTUnwrap(cut.lines[0].glyphs.first(where: \.isToken))
        XCTAssertTrue(cut.truncated && token.style.underline && token.style.strikethrough)
        XCTAssertEqual(token.style.color, blue)
        XCTAssertEqual(token.style.kern, 2)
        XCTAssertEqual(cut.lines[0].glyphIndex(at: 5), 0)
        XCTAssertNil(cut.lines[0].glyphIndex(at: cut.size.width + 5))
        if let serif = LoomFont.named("Georgia", size: 14) {
            let line = LoomClusterText([.init("Today", style: LoomClusterStyle(font: serif))], shaper: PlainShaper())
            let aligned = try XCTUnwrap(LoomStackedLines(line, maxWidth: 200)), unaligned = try XCTUnwrap(LoomStackedLines(line, maxWidth: 200, alignsToSystemBaseline: false))
            let compact = try XCTUnwrap(LoomStackedLines(line, maxWidth: 200, mode: .compact))
            let lift = LoomTextBaseline.lift(serif, lineHeight: aligned.lineHeight, spacing: LoomTextBaseline.spacing(lineHeight: aligned.lineHeight))
            XCTAssertEqual(aligned.origins[0].y - unaligned.origins[0].y, lift, accuracy: 0.01)
            XCTAssertEqual(compact.origins[0].y, unaligned.origins[0].y, accuracy: 0.01)
        }
    }

    #if !canImport(CoreGraphics)
    private func ink(_ source: String, theme: LoomTheme = .light, labels: [String: LoomCoreTextBackend.Label] = [:]) throws -> LoomContextInk {
        let ink = LoomContextInk(document: try LoomCompiler.compile(source))
        ink.prepare(state: [:], size: CGSize(width: 200, height: 100), theme: theme, images: [:], labels: labels)
        return ink
    }

    func testInkLaysOutADocumentAndReportsItsParts() throws {
        let ink = try ink("""
        VStack {
            Rect().frame(width: 40, height: 20).corner(6).id("box")
        }.padding(5)
        """)
        let box = try XCTUnwrap(ink.geometry(of: "box"))
        XCTAssertEqual(box.frame.size, CGSize(width: 40, height: 20))
        XCTAssertEqual(box.topLeading, 6)
        XCTAssertNil(ink.geometry(of: "missing"))
        XCTAssertGreaterThanOrEqual(ink.size.height, 30)
    }

    private final class Backend: LoomInkBackend {
        var scenes: [LoomInkScene] = []
        func image(of picture: LoomVectorPicture) -> LoomPixelImage? { nil }
        func image(of scene: LoomInkScene, width: Int, height: Int, space: LoomColorSpace?, over previous: LoomPixelImage?) -> LoomPixelImage? {
            scenes.append(scene)
            return LoomPixelImage(width: width, height: height, bytesPerRow: width * 4, pixels: [UInt8](repeating: 0, count: width * height * 4))
        }
        func draw(_ scene: LoomInkScene, in context: LoomDrawingContext, dirtyRect: CGRect) -> Bool { false }
    }

    func testInkAsksTheHostForPixels() throws {
        let ink = try ink("Rect().frame(width: 40, height: 20)")
        XCTAssertNil(ink.renderedImage(scale: 2))
        let backend = Backend()
        LoomPictureBackends.current = backend
        defer { LoomPictureBackends.current = nil }
        let image = try XCTUnwrap(ink.renderedImage(scale: 2))
        XCTAssertEqual(image.width, Int(ink.size.width * 2))
        XCTAssertEqual(backend.scenes.first?.frame.size, ink.size)
        XCTAssertNil(ink.renderedImage(scale: 1, over: image))
    }

    func testLabelKeepsRunsColorsAndSpacers() throws {
        LoomTextShapers.current = PlainShaper()
        defer { LoomTextShapers.reset() }
        var spacer = LoomCoreTextBackend.Label.Span(" ", font: font)
        spacer.spacer = .init(width: 33, ascent: 5, descent: 1)
        let label = LoomCoreTextBackend.Label(spans: [.init("ab", font: font, color: .white), spacer, .init("c", font: font)])
        XCTAssertEqual(label.string, "ab c")
        XCTAssertEqual(label.line.metrics.width, 63)
        XCTAssertEqual(label.firstColor, .white)
        XCTAssertEqual(label.foreground(at: 3), .black)
        XCTAssertNil(label.foreground(at: 4))
        XCTAssertEqual(label.replacingForeground(.clear).foreground(at: 3), .clear)
        XCTAssertEqual(label, LoomCoreTextBackend.Label(input: label.bridged))
        let layout = try XCTUnwrap(label.layout(width: 100))
        XCTAssertEqual(layout.lines.count, 1)
        XCTAssertEqual(layout.string.length, 4)
        XCTAssertFalse(layout.measuredGlyphInk().bounds.isEmpty)
    }

    func testLabelLayoutReusesAnEqualRequest() {
        let label = LoomCoreTextBackend.Label("hello world", font: font)
        let first = LoomCoreTextBackend.LabelLayout(label, width: 40)
        XCTAssertTrue(LoomCoreTextBackend.LabelLayout.reusing(first, label, width: 40) === first)
        XCTAssertFalse(LoomCoreTextBackend.LabelLayout.reusing(first, label, width: 41) === first)
        XCTAssertLessThanOrEqual(first.firstLineWidth, 40)
    }

    func testMarkdownLabelMarksBoldAndLinks() {
        let bold = LoomFont.boldSystemFont(ofSize: 10)
        let label = LoomCoreTextBackend.Label.markdown("a **b** [c](d)", font: font, boldFont: bold, color: .black, linkColor: .white)
        XCTAssertEqual(label.string, "a b c")
        XCTAssertEqual(label.bridged.attribute(.font, at: 2, effectiveRange: nil) as? LoomFont, bold)
        XCTAssertEqual(label.bridged.attribute(.link, at: 4, effectiveRange: nil) as? String, "d")
        XCTAssertEqual(label.foreground(at: 4), .white)
    }

    func testRequestWrapsBeforeTruncatingReachesLayout() throws {
        LoomTextShapers.current = DirectionalShaper()
        let backend = LoomCoreTextBackend.shared
        let standard = try XCTUnwrap(backend.coreLayout(LoomTextRequest("ab\ncdefgh", font: FontSpec(size: 10), maxWidth: 40, lineLimit: 1), theme: .light))
        XCTAssertTrue(standard.truncated)
        XCTAssertEqual(standard.size.width, 30)
        var request = LoomTextRequest("ab\ncdefgh", font: FontSpec(size: 10), maxWidth: 40, lineLimit: 1)
        request.wrapsBeforeTruncating = true
        let wrapped = try XCTUnwrap(backend.coreLayout(request, theme: .light))
        XCTAssertTrue(wrapped.truncated)
        XCTAssertEqual(wrapped.size.width, 40)
    }
    #endif
}
