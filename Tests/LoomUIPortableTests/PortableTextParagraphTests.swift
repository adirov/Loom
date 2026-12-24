#if LOOM_PORTABLE
import Foundation
import LoomCore
@testable import LoomUI
import XCTest

final class PortableTextParagraphTests: XCTestCase {
    private let font = LoomFont.systemFont(ofSize: 13)

    private func text(_ string: String) -> LoomTypesetter.Text { LoomTypesetter.Text(string, font: font) }

    private func paragraph(_ string: String, width: CGFloat, _ alignment: LoomLabelAlignment? = nil) -> LoomTextKitParagraph {
        LoomTextKitParagraph(.init(string, font: font, color: .black, alignment: alignment), width: width, padding: 5)
    }

    func testAnEmptyTextAndANarrowBoxKeepTheirHeight() {
        let line = text("A").containerSize(width: 1000)
        XCTAssertGreaterThan(text("").containerSize(width: 1000).height, 0)
        XCTAssertEqual(text("").containerSize(width: 1000).width, 10)
        XCTAssertNil(text("").containerLayout(width: 1000).lastLine)
        XCTAssertEqual(text("A").containerSize(width: 4), CGSize(width: 4, height: line.height))
        XCTAssertEqual(text("A").containerSize(width: 10), CGSize(width: 10, height: line.height))
        XCTAssertEqual(text("A").containerSize(width: 12), CGSize(width: 12, height: line.height))
        XCTAssertEqual(text("A").layoutSize, line)
        XCTAssertEqual(paragraph("a  b c", width: 4).container.lineFragments.map(\.text), ["a  ", "b ", "c"])
    }

    func testATextWithoutALimitKeepsItsWidth() {
        for string in ["one two", "\u{05E9}\u{05DC}\u{05D5}\u{05DD}"] {
            let wide = text(string).containerSize(width: 1000)
            XCTAssertGreaterThan(wide.width, 10)
            XCTAssertEqual(text(string).layoutSize.width, wide.width, accuracy: 0.01)
            XCTAssertEqual(text(string).layoutSize.height, wide.height)
        }
    }

    func testALineBreakAtTheEndOpensALine() {
        let line = text("A").containerSize(width: 1000).height
        let laid = text("A\n").containerLayout(width: 1000)
        XCTAssertEqual(laid.size.height, line * 2)
        XCTAssertEqual(laid.lastLine, NSRange(location: 0, length: 2))
        XCTAssertEqual(text("A\n\n").containerLayout(width: 1000).lastLine, NSRange(location: 2, length: 1))
    }

    func testATextIsMeasuredAsTheEditorLaysItOut() {
        let string = "one two three four five six\nseven", editor = TextEditorTypesetterLayout(width: 80, padding: 5)
        editor.setText(NSAttributedString(string: string, attributes: [.font: font]))
        let laid = text(string).containerLayout(width: 80)
        XCTAssertEqual(laid.size, editor.used.size)
        XCTAssertEqual(laid.lastLine, NSRange(location: 28, length: 5))
    }

    func testAParagraphTellsItsLinesAndFollowsItsWidth() throws {
        let string = "one two three four\nfive", paragraph = paragraph(string, width: 60), height = paragraph.size.height
        XCTAssertGreaterThan(paragraph.container.lineFragments.count, 2)
        paragraph.container.size.width = 1000
        XCTAssertLessThan(paragraph.size.height, height)
        let lines = paragraph.container.lineFragments
        XCTAssertEqual(lines.map(\.text), ["one two three four\n", "five"])
        XCTAssertEqual(lines.map(\.frame.minY), [0, paragraph.size.height / 2])
        XCTAssertEqual(paragraph.boundingRect.minX, 5)
        XCTAssertEqual(paragraph.boundingRect.height, paragraph.size.height)
        let layout = try XCTUnwrap(paragraph.layout(size: CGSize(width: 200, height: 90)))
        XCTAssertEqual(layout.size, CGSize(width: 200, height: 90))
        XCTAssertEqual(layout.origins.map(\.x), [5, 5])
        XCTAssertEqual(layout.origins[1].y - layout.origins[0].y, paragraph.size.height / 2)
        XCTAssertEqual(layout.string as String, string)
    }

    func testAParagraphKeepsTheAlignmentOfItsLabel() {
        func edges(_ alignment: LoomLabelAlignment) -> [CGFloat] {
            paragraph("one", width: 100, alignment).container.lineFragments.flatMap { [$0.frame.minX, 100 - $0.frame.maxX] }
        }
        XCTAssertEqual(edges(.left).first, 0)
        XCTAssertEqual(edges(.right).last ?? -1, 0, accuracy: 0.001)
        XCTAssertEqual(edges(.center)[0], edges(.center)[1], accuracy: 0.001)
        XCTAssertGreaterThan(edges(.center)[0], 0)
    }

    private final class Backend: LoomTextPictureBackend {
        var places: [(origin: CGPoint, scale: CGFloat)] = []
        func image(of picture: LoomVectorPicture) -> LoomPixelImage? { nil }

        func image(of texts: [LoomPlacedText], width: Int, height: Int, scale: CGFloat) -> LoomPixelImage? {
            places += texts.map { ($0.origin, scale) }
            var pixels = [UInt8](repeating: 0, count: width * height * 4)
            for index in 0 ..< 8 { pixels[index] = 255 }
            return LoomPixelImage(width: width, height: height, bytesPerRow: width * 4, pixels: pixels)
        }
    }

    func testAParagraphIsDrawnOverWhatAContextHolds() throws {
        let backend = Backend(), before = LoomPictureBackends.current, paragraph = paragraph("one", width: 100)
        defer { LoomPictureBackends.current = before }
        LoomPictureBackends.current = backend
        let context = try XCTUnwrap(LoomRasterSpace.context(width: 4, height: 2))
        context.setFillColor(LoomColor(red: 1, green: 0, blue: 0, alpha: 1))
        context.fill(CGRect(x: 0, y: 0, width: 4, height: 2))
        context.translateBy(x: 0, y: 2)
        context.scaleBy(x: 2, y: -2)
        context.clip(to: CGRect(x: 0.5, y: 0, width: 1.5, height: 1))
        paragraph.draw(in: context, at: CGPoint(x: 3, y: 4))
        XCTAssertEqual(backend.places.map(\.origin), [CGPoint(x: 3, y: 4)])
        XCTAssertEqual(backend.places.map(\.scale), [2])
        let grid = try XCTUnwrap(context.makeImage().flatMap { LoomPixelGrid($0) })
        XCTAssertEqual((0 ..< 2).map { y in (0 ..< 4).map { grid.bytes($0, y).x } }, [[0, 255, 0, 0], [0, 0, 0, 0]])
        LoomPictureBackends.current = nil
        paragraph.draw(in: context, at: .zero)
        XCTAssertNil(context.makeImage(), "a picture that misses its text is not given out")
    }
}
#endif
