#if LOOM_PORTABLE && !canImport(CoreText)
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class HostTextRegistryTests: XCTestCase {
    private final class Shaper: LoomTextShaper {
        func clusters(of text: String, style: LoomClusterStyle) -> [LoomGlyphCluster] {
            text.indices.map { LoomGlyphCluster(range: NSRange($0..<text.index(after: $0), in: text), advance: 10) }
        }

        func readingParts(of text: String) -> [LoomReadingPart] {
            text == "אב cd 12 הו" ? [(3, 1), (8, 2), (11, 1)].map { LoomReadingPart(end: $0.0, level: $0.1, paragraph: 1) } : LoomEstimatedTextShaper().readingParts(of: text)
        }
    }

    private final class Cache: HostTextCache {
        var removed: [String] = []
        func remove(_ id: String, through generation: UInt64) { removed.append(id) }
    }

    private let font = LoomFont.systemFont(ofSize: 10), bold = LoomFont.systemFont(ofSize: 10, weight: .bold)

    override func setUp() { LoomTextShapers.current = Shaper() }
    override func tearDown() { LoomTextShapers.reset() }

    private func layout(_ text: String = "one two three", width: CGFloat = 80, lineLimit: Int? = nil, truncation: LoomTextTruncation = .end) throws -> LoomHostTextLayout {
        try XCTUnwrap(LoomCoreTextBackend.Label(text, font: font, color: .black).layout(width: width, lineLimit: lineLimit, truncation: truncation))
    }

    func testTheOldestTextLeavesFirstAndItsCachesHearAboutIt() throws {
        let registry = LoomHostText(limit: 2, keepsTextForRegistration: true), first = Cache(), second = Cache(), text = try layout()
        registry.register("a", text)
        registry.register("b", text)
        XCTAssertNotNil(registry.entry("a", attaching: first))
        XCTAssertNotNil(registry.entry("a", attaching: second))
        XCTAssertNotNil(registry.entry("a", attaching: second))
        registry.register("c", text)
        XCTAssertNil(registry.layout("b"))
        XCTAssertEqual(registry.count, 2)
        let generation = registry.register("a", text)
        XCTAssertEqual(first.removed, ["a"])
        XCTAssertEqual(second.removed, ["a"])
        XCTAssertTrue(registry.isCurrent("a", generation))
        XCTAssertTrue(registry.isNewestRegistration(generation))
        registry.unregister("a")
        XCTAssertFalse(registry.isCurrent("a", generation))
        registry.removeAll()
        XCTAssertEqual(registry.count, 0)
        XCTAssertEqual(registry.cost, 0)
    }

    private func places(_ text: String) throws -> [String] {
        try layout(text, width: 1000).pieces.map { "[\($0.text)] \(Int($0.frame.minX))..\(Int($0.frame.maxX))" }
    }

    func testARightToLeftPieceBeginsAtItsLastLetterAndNotAtTheSpaceAfterIt() throws {
        XCTAssertEqual(try places("אב cd 12 הו"), ["[ הו] 0..30", "[cd 12] 30..80", "[אב] 90..110"])
        XCTAssertEqual(try places("אב  cd"), ["[cd] 0..20", "[אב] 40..60"])
        XCTAssertEqual(try places("ab אב cd"), ["[ab ] 0..30", "[אב] 30..50", "[ cd] 50..80"])
        XCTAssertEqual(try places("ab cd "), ["[ab cd ] 0..60"])
    }

    func testAScopeLeavesAlone() throws {
        let registry = LoomHostText(), text = try layout()
        XCTAssertEqual(registry.admit([("row/1", text), ("row/2", text), ("rows/1", text)])?.count, 3)
        XCTAssertNil(registry.admit([("row/1", text)]))
        registry.removeScope("row")
        XCTAssertNil(registry.layout("row/1"))
        XCTAssertNotNil(registry.layout("rows/1"))
    }

    func testALayerHostKeepsItsOwnRegistry() throws {
        let registry = LoomHostText(limit: 1, keepsTextForRegistration: false), document = try LoomCompiler.compile("Rect()")
        for host in [LoomLayerHost(document: document, trust: .app, hostTextRegistry: registry),
                     LoomLayerHost(document: document, context: LoomUIContext(theme: .light, localize: { $0 }), trust: .app, hostTextRegistry: registry)] {
            XCTAssertTrue(host.view.hostTextRegistry === registry)
        }
        XCTAssertNil(LoomLayerHost(document: document, trust: .app).view.hostTextRegistry)
    }

    func testPiecesFollowStylesLinesAndCuts() throws {
        let label = LoomCoreTextBackend.Label(spans: [LoomCoreTextBackend.Label.Span("one ", font: font), LoomCoreTextBackend.Label.Span("two three", font: bold)])
        let text = try XCTUnwrap(label.layout(width: 80)), pieces = text.pieces
        XCTAssertEqual(pieces.map(\.text), ["one ", "two ", "three"])
        XCTAssertEqual(pieces.map(\.line), [0, 0, 1])
        XCTAssertEqual(pieces.map { $0.style.font.face.weight }, [.regular, .bold, .bold])
        XCTAssertEqual(pieces.map(\.frame.minX), [0, 40, 0])
        XCTAssertEqual(pieces.map(\.baseline), [text.origins[0].y, text.origins[0].y, text.origins[1].y])
        let cut = try layout(lineLimit: 1).pieces
        XCTAssertEqual(cut.last?.text, "\u{2026}")
        XCTAssertEqual(cut.last?.isMark, true)
        XCTAssertEqual(try layout().frames(of: NSRange(location: 4, length: 9)).map { [$0.minX, $0.maxX] }, [[40, 80], [0, 50]])
    }

    func testARangeHasAFrameForEachPartOfALineThatMixesDirections() throws {
        let mixed = try layout("אב cd 12 הו", width: 1000), cut = try layout(width: 70, lineLimit: 1, truncation: .middle)
        let rightToLeft = try layout("אבגדהוזחט", width: 70, lineLimit: 1, truncation: .middle)
        let shortened = try layout("e\u{301}bcאבגד", width: 60, lineLimit: 1)
        let ranges = [(mixed, 0..<5), (mixed, 0..<11), (cut, 0..<13), (rightToLeft, 0..<9), (shortened, 0..<8), (shortened, 0..<1), (shortened, 1..<2)]
        let edges = ranges.map { text, range in text.frames(of: NSRange(range)).map { [$0.minX, $0.maxX] } }
        XCTAssertEqual(edges, [[[30, 50], [80, 110]], [[0, 110]], [[0, 70]], [[0, 70]], [[0, 30], [40, 60]], [[0, 10]], []])
    }

    func testHiddenTextHasNoPieces() throws {
        let text = try layout(width: 500).withSpoilers([(NSRange(location: 4, length: 3), CGRect(x: 40, y: 0, width: 30, height: 10))], color: .black)
        XCTAssertEqual(text.pieces.map(\.text), ["one ", " three"])
        XCTAssertEqual(text.pieces.map(\.frame.minX), [0, 70])
    }

    func testMarksKeepTheirPlaceBetweenTheLines() throws {
        func mark(_ width: CGFloat) -> (rect: CGRect, color: LoomColor) { (CGRect(x: 0, y: 0, width: width, height: 1), .black) }
        let label = LoomCoreTextBackend.Label("one two three", font: font, color: .black), text = try XCTUnwrap(label.layout(width: 80))
        let marked = try XCTUnwrap(label.hostLayout(lines: text.lines, origins: text.origins, size: text.size, lineHeight: text.lineHeight, paletteIdentity: 0, lineFills: [[mark(2), mark(3)], []]))
        XCTAssertEqual(marked.withFills([mark(4)], backgroundFills: [mark(1)]).steps.map { step -> String in
            switch step {
            case let .fill(rect, _): return "\(Int(rect.width))"
            case let .letters(pieces): return pieces.map(\.text).joined()
            }
        }, ["1", "one two ", "2", "3", "three", "4"])
    }

    func testAFontKeepsItsLookAsASpec() {
        XCTAssertEqual(FontSpec(bold), FontSpec(size: 10, weight: "bold"))
        XCTAssertEqual(FontSpec(.systemFont(ofSize: 9, weight: .ultraLight)).weight, "ultraLight")
        XCTAssertEqual(FontSpec(.monospacedDigitSystemFont(ofSize: 9, weight: .regular)).digits, true)
    }

    func testAFontKeepsItsDesignAsADescription() {
        XCTAssertNil(FontSpec(.systemFont(ofSize: 9)).designName)
        for design in ["rounded", "serif", "monospaced", "app"] { XCTAssertEqual(FontSpec(LoomFont.systemFont(ofSize: 9).designed(design, size: 9)).designName, design) }
        XCTAssertEqual(FontSpec(.monospacedSystemFont(ofSize: 9, weight: .regular)).designName, "monospaced")
    }
}
#endif
