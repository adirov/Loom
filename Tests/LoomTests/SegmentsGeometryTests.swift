import LoomCompiler
import LoomCore
import XCTest

final class SegmentsGeometryTests: XCTestCase {
    func testAMenuGetsTheTitleUnderThePointer() {
        let slots = [CGRect(x: 3, y: 3, width: 40, height: 34), CGRect(x: 43, y: 3, width: 60, height: 34)]
        XCTAssertEqual([2.9, 3, 42.9, 43, 102.9, 103].map { LoomSegmentsGeometry.slot(at: $0, frames: slots) }, [nil, 0, 0, 1, 1, nil])
        XCTAssertNil(LoomSegmentsGeometry.slot(at: 3, frames: []))
    }

    func testTheSizeFollowsTheTitlesUnlessTheDocumentGivesAWidth() throws {
        func size(_ widths: [CGFloat] = [99.5, 60], _ options: String = "", _ modifiers: String = "", icons: Bool = false, in maxWidth: CGFloat = .infinity) throws -> CGSize? {
            let runtime = LoomTestPage(document: try LoomCompiler.compile("ZStack { Segments(titles: [\"A\"], selected: 0\(options))\(modifiers) }"))
            let segments = try XCTUnwrap(runtime.root.children.first)
            XCTAssertEqual(segments.kind, .segments)
            return LoomSegmentsGeometry.size(segments.style, labelWidths: widths, hasIcons: icons, maxWidth: maxWidth)
        }
        XCTAssertEqual(try size(), CGSize(width: 230, height: 40))
        XCTAssertEqual(try size([99.5, 60], ", compact: true"), CGSize(width: 230, height: 30))
        XCTAssertEqual(try size(in: 200), CGSize(width: 200, height: 40))
        XCTAssertNil(try size([20, 30]))
        XCTAssertEqual(try size([20, 30], icons: true), CGSize(width: 120, height: 40))
        XCTAssertEqual(try size([20, 30], ", fit: true"), CGSize(width: 120, height: 40))
        for modifier in [".frame(width: 300)", ".fillWidth()", ".frame(width: \"50%\")"] { XCTAssertNil(try size([99.5, 60], "", modifier), modifier) }
        XCTAssertEqual(try size([20, 30], ", overlapping: true"), CGSize(width: 90, height: 40))
        XCTAssertEqual(try size([20, 30], ", overlapping: true, compact: true", ".frame(width: 300)", in: 50), CGSize(width: 90, height: 30))
        XCTAssertEqual(try size([], ", overlapping: true"), CGSize(width: 0, height: 40))
    }

    func testTitlesHaveTheirOwnSizeAndWeight() {
        let base = FontSpec(style: "title", size: 30, weight: "bold", monospaced: true, digits: true, lineHeightBits: 7, design: 2)
        let font = LoomSegmentsGeometry.titleFont(base, compact: false)
        XCTAssertEqual(font, FontSpec(size: 14, weight: "medium", design: 2))
        XCTAssertEqual(LoomSegmentsGeometry.titleFont(base, compact: true).size, 13)
        let style = LoomCompactSegmentStyle(height: 20, fontSize: 11, minimumSlotWidth: 30, titleInset: 4, selectionInset: 2, springDuration: 0.2,
                                            track: .token("card"), selection: .token("accent"), inactiveText: .token("text"))
        XCTAssertEqual(LoomSegmentsGeometry.titleFont(base, compact: true, style: style).size, 11)
    }
}
