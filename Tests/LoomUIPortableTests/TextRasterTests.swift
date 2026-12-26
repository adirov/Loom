#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation
@testable import LoomUI
import XCTest

final class TextRasterTests: XCTestCase {
    private final class Backend: LoomTextPictureBackend {
        var calls: [(texts: [LoomPlacedText], width: Int, height: Int, scale: CGFloat)] = []
        func image(of picture: LoomVectorPicture) -> LoomPixelImage? { nil }

        func image(of texts: [LoomPlacedText], width: Int, height: Int, scale: CGFloat) -> LoomPixelImage? {
            calls.append((texts, width, height, scale))
            return LoomRasterSpace.context(width: width, height: height)?.makeImage()
        }
    }

    private let backend = Backend(), font = LoomFont.systemFont(ofSize: 13), before = LoomPictureBackends.current

    override func setUp() { LoomPictureBackends.current = backend }
    override func tearDown() { LoomPictureBackends.current = before }

    private func alphas(_ image: LoomPixelImage?) throws -> [[UInt8]] {
        let grid = try XCTUnwrap(image.flatMap { LoomPixelGrid($0) })
        return (0 ..< grid.height).map { y in (0 ..< grid.width).map { grid.bytes($0, y).w } }
    }

    func testAnImageIsDrawnInThePlaceAndDirectionThatWereAskedFor() throws {
        let rect = CGRect(x: 10, y: 20, width: 2, height: 2), draw: (LoomDrawingContext) -> Void = { $0.fill(CGRect(x: 10, y: 20, width: 1, height: 1)) }
        XCTAssertEqual(try alphas(LoomRaster.image(in: rect, scale: 1, draw: draw)), [[255, 0], [0, 0]])
        XCTAssertEqual(try alphas(LoomRaster.image(in: rect, scale: 1, flipped: false, draw: draw)), [[0, 0], [255, 0]])
        XCTAssertEqual(try alphas(LoomRaster.image(in: rect, scale: 2, draw: draw)), [[255, 255, 0, 0], [255, 255, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0]])
        XCTAssertNil(LoomRaster.image(in: .zero, scale: 1, draw: draw))
    }

    func testTextIsHandedOverWithItsPlaceFromTheTop() throws {
        let label = LoomCoreTextBackend.Label("Abc", font: font, color: .black), size = CGSize(width: 40, height: 30)
        let image = try XCTUnwrap(LoomRaster.text(size: size, scale: 2) { label.draw(at: CGPoint(x: 3, y: 4)) })
        XCTAssertEqual([image.width, image.height], [80, 60])
        XCTAssertNotNil(LoomRaster.text(size: size, scale: 2, flipped: false) { label.draw(at: CGPoint(x: 3, y: 4)) })
        XCTAssertNotNil(label.picture(size: size, at: CGPoint(x: 1, y: 2), scale: 2))
        XCTAssertEqual(backend.calls.map(\.width), [80, 80, 80])
        XCTAssertEqual(backend.calls.map(\.scale), [2, 2, 2])
        XCTAssertEqual(backend.calls.map { $0.texts.map { $0.layout.string as String } }, [["Abc"], ["Abc"], ["Abc"]])
        XCTAssertEqual(backend.calls.map { $0.texts.map(\.origin) }, [[CGPoint(x: 3, y: 4)], [CGPoint(x: 3, y: 26 - label.size.height)], [CGPoint(x: 1, y: 28 - label.size.height)]])
        label.draw(at: .zero)
        XCTAssertEqual(backend.calls.count, 3)
    }

    func testALineIsCentredByItsInk() throws {
        let label = LoomCoreTextBackend.Label("Ag", font: font, color: .black), ink = label.ink(scale: 2)
        XCTAssertNotNil(label.centeredPicture(size: CGSize(width: 40, height: 30), scale: 2))
        let text = try XCTUnwrap(backend.calls.first?.texts.first), start = try XCTUnwrap(text.layout.origins.first)
        XCTAssertEqual(text.origin.x + start.x + ink.midX, 20, accuracy: 0.5)
        XCTAssertEqual(text.origin.y + start.y - ink.midY, 15, accuracy: 0.5)
        var drawing = LoomPictureDrawing(size: CGSize(width: 40, height: 30), scale: 2)
        drawing.drawCentered(label, in: drawing.bounds)
        XCTAssertNotNil(drawing.image())
        XCTAssertEqual(backend.calls.map(\.scale), [2, 2])
        XCTAssertNil(LoomCoreTextBackend.Label("", font: font).centeredPicture(size: CGSize(width: 40, height: 30), scale: 2))
    }

    private final class ThreadedBackend: LoomTextPictureBackend, LoomContextPictureBackend {
        var frames: [CGRect] = []
        func image(of picture: LoomVectorPicture) -> LoomPixelImage? { nil }
        func image(of texts: [LoomPlacedText], width: Int, height: Int, scale: CGFloat) -> LoomPixelImage? { nil }
        func image(of ink: LoomInkScene, region: CGRect, scale: CGFloat) -> LoomPixelImage? { nil }
        func image(of text: LoomHostTextLayout, in frame: CGRect, scale: CGFloat) -> LoomPixelImage? {
            frames.append(frame)
            return LoomRasterSpace.context(width: Int(frame.width * scale), height: Int(frame.height * scale))?.makeImage()
        }
    }

    func testACentredLineIsDrawnByTheBackendThatWorksOnEveryThread() throws {
        let label = LoomCoreTextBackend.Label("Ag", font: font, color: .black), size = CGSize(width: 40, height: 30), threaded = ThreadedBackend()
        XCTAssertNotNil(label.centeredPicture(size: size, scale: 2))
        LoomPictureBackends.current = threaded
        XCTAssertNotNil(label.centeredPicture(size: size, scale: 2))
        let origin = try XCTUnwrap(backend.calls.first?.texts.first).origin
        XCTAssertEqual(threaded.frames, [CGRect(x: -origin.x, y: -origin.y, width: 40, height: 30)])
    }

    func testTextThatCannotBeDrawnRightGivesNoImage() throws {
        let size = CGSize(width: 40, height: 30), plain = LoomCoreTextBackend.Label("Abc", font: font), span = LoomCoreTextBackend.Label.Span("2", font: font)
        var raised = span, marked = span, spaced = span, thick = span
        raised.baseline = 4
        marked.background = .black
        spaced.spacer = LoomTextSpacer(width: 8, ascent: 8, descent: 0)
        thick.underlineStyle = 2
        for span in [raised, marked, spaced, thick] {
            XCTAssertNil(LoomRaster.text(size: size, scale: 1) {
                plain.draw(at: .zero)
                LoomCoreTextBackend.Label(spans: [span]).draw(at: .zero)
            })
        }
        XCTAssertEqual(backend.calls.count, 0)
        LoomPictureBackends.current = nil
        XCTAssertNil(LoomRaster.text(size: size, scale: 1) { plain.draw(at: .zero) })
        XCTAssertEqual(try alphas(LoomRaster.text(size: CGSize(width: 2, height: 1), scale: 1) {}), [[0, 0]])
    }

    #if !canImport(CoreText)
    private final class Shaper: LoomTextShaper {
        func clusters(of text: String, style: LoomClusterStyle) -> [LoomGlyphCluster] {
            var location = 0
            return text.map { character in
                defer { location += character.utf16.count }
                return LoomGlyphCluster(range: NSRange(location: location, length: character.utf16.count), advance: 10, hasColor: character == "\u{1F600}")
            }
        }
    }

    func testTheRunsOfALineTellWhichGlyphsAreColored() throws {
        LoomTextShapers.current = Shaper()
        defer { LoomTextShapers.reset() }
        var kerned = LoomCoreTextBackend.Label.Span("d", font: .boldSystemFont(ofSize: 13))
        kerned.kern = 2
        let bold = LoomFont.boldSystemFont(ofSize: 13), text = LoomCoreTextBackend.Label(spans: [.init("ab\u{1F600}\u{1F600}c", font: font), kerned])
        let runs = text.line.runs, fonts = runs.compactMap { LoomFont.attribute($0.attributes[.font]) }
        XCTAssertEqual(runs.map(\.range), [NSRange(location: 0, length: 2), NSRange(location: 2, length: 4), NSRange(location: 6, length: 1), NSRange(location: 7, length: 1)])
        XCTAssertEqual(fonts.map(\.hasColorGlyphs), [false, true, false, false])
        XCTAssertEqual([fonts[0], fonts[3]], [font, bold])
        XCTAssertEqual(fonts[1].pointSize, 13)
        XCTAssertEqual(runs.map { $0.attributes[.kern] as? CGFloat }, [nil, nil, nil, 2])
        let mixed = LoomCoreTextBackend.line("a\u{05D0}\u{05D0}", font: font).runs
        XCTAssertEqual(mixed.map(\.range), [NSRange(location: 0, length: 1), NSRange(location: 1, length: 2)])
        XCTAssertEqual(mixed.map(\.isRightToLeft), [false, true])
        XCTAssertFalse(LoomCoreTextBackend.line("plain", font: font).runs.contains { LoomFont.attribute($0.attributes[.font])?.hasColorGlyphs == true })
    }
    #endif

    func testAViewKnowsWhetherItIsInsideASecretField() {
        let outer = LoomHostView(), between = LoomHostView(), inner = LoomHostView(), before = LoomHostMotion.onNeedsFrame
        defer { LoomHostMotion.onNeedsFrame = before }
        outer.addSubview(between)
        between.addSubview(inner)
        XCTAssertFalse(inner.isInSecureTextField)
        var frames = 0
        LoomHostMotion.onNeedsFrame = { frames += 1 }
        outer.setAccessibilitySubrole(.secureTextField)
        XCTAssertEqual(frames, 1)
        XCTAssertTrue(outer.isInSecureTextField)
        XCTAssertTrue(inner.isInSecureTextField)
        XCTAssertNil(inner.accessibilitySubrole())
        outer.setAccessibilitySubrole(nil)
        XCTAssertFalse(inner.isInSecureTextField)
    }

    func testLastLineEllipsisKeepsBaseFontWithoutLeakingUnderlineAndHitsCharacters() throws {
        let label = LoomCoreTextBackend.Label(spans: [.init("ab ", font: .systemFont(ofSize: 13), color: .black), .init("cdefghijkl", font: .systemFont(ofSize: 20), color: .white, underline: true)])
        let layout = try XCTUnwrap(label.layout(width: 55, lineLimit: 1))
        let mark = try XCTUnwrap(layout.pieces.last(where: \.isMark))
        XCTAssertEqual(mark.style.font.pointSize, 13, accuracy: 0.01)
        XCTAssertFalse(mark.style.underline)
        XCTAssertEqual(layout.character(at: CGPoint(x: -5, y: layout.origins[0].y)).nearest, 0)
        XCTAssertTrue(layout.character(at: CGPoint(x: 2, y: layout.origins[0].y - 2)).isInside)
    }
}
#endif
