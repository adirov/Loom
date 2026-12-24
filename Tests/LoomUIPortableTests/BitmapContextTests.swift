#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomGeometry
@testable import LoomUI
import XCTest

final class BitmapContextTests: XCTestCase {
    private let page = CGRect(x: 0, y: 0, width: 8, height: 4)

    private func context(_ height: Int = 4) throws -> LoomDrawingContext { try XCTUnwrap(LoomRasterSpace.context(width: 8, height: height)) }

    private func alphas(_ context: LoomDrawingContext) throws -> [[Int]] {
        let grid = try XCTUnwrap(context.makeImage().flatMap { LoomPixelGrid($0) })
        return (0 ..< grid.height).map { y in (0 ..< grid.width).map { Int(grid.bytes($0, y).w) } }
    }

    private func filled(_ height: Int = 4, _ clip: (LoomDrawingContext) -> Void) throws -> [[Int]] {
        let context = try context(height)
        clip(context)
        context.fill(CGRect(x: 0, y: 0, width: 8, height: 4))
        return try alphas(context)
    }

    private func full(_ row: Int...) -> [Int] { row.map { $0 * 255 } }

    func testTheClipOfSeveralRectsIsTheirUnion() throws {
        let context = try context()
        context.clip(to: [CGRect(x: 0, y: 0, width: 2, height: 2), CGRect(x: 1, y: 1, width: 4.5, height: 2)])
        XCTAssertEqual(context.boundingBoxOfClipPath, CGRect(x: 0, y: 0, width: 5.5, height: 3))
        context.fill(page)
        XCTAssertEqual(try alphas(context), [full(0, 0, 0, 0, 0, 0, 0, 0), [0, 255, 255, 255, 255, 128, 0, 0], [255, 255, 255, 255, 255, 128, 0, 0], full(1, 1, 0, 0, 0, 0, 0, 0)])
    }

    func testRectsThatMeetInsideAPixelLeaveNoSeam() throws {
        let rects = [CGRect(x: 0, y: 0, width: 2.5, height: 1), CGRect(x: 2.5, y: 0, width: 2.7, height: 1)]
        for clip in [{ $0.clip(to: rects) }, { $0.addRects(rects); $0.clip(using: .evenOdd) }] as [(LoomDrawingContext) -> Void] {
            XCTAssertEqual(try filled(1, clip), [[255, 255, 255, 255, 255, 51, 0, 0]])
        }
    }

    func testAnEvenOddClipLeavesOutWhatTwoRectsShare() throws {
        let rects = [CGRect(x: 0, y: 0, width: 4, height: 3), CGRect(x: 2, y: 1, width: 4.5, height: 3)]
        XCTAssertEqual(try filled { $0.addRects(rects); $0.clip(using: .evenOdd) }, [[0, 0, 255, 255, 255, 255, 128, 0], [255, 255, 0, 0, 255, 255, 128, 0], [255, 255, 0, 0, 255, 255, 128, 0], full(1, 1, 1, 1, 0, 0, 0, 0)])
        XCTAssertEqual(try filled { $0.addRects(rects); $0.clip(using: .winding) }[1], [255, 255, 255, 255, 255, 255, 128, 0])
    }

    func testAClipWithoutRectsChangesNothingAndAnEmptyRectHidesAll() throws {
        let all = [[Int]](repeating: full(1, 1, 1, 1, 1, 1, 1, 1), count: 4), none = [[Int]](repeating: full(0, 0, 0, 0, 0, 0, 0, 0), count: 4)
        XCTAssertEqual(try filled { $0.clip(to: []) }, all)
        XCTAssertEqual(try filled { $0.clip(using: .evenOdd) }, all)
        XCTAssertEqual(try filled { $0.clip(to: CGRect.null) }, all)
        XCTAssertEqual(try filled { $0.clip(to: CGRect(x: 1, y: 0, width: 0, height: 2)) }, none)
        XCTAssertEqual(try filled { $0.addRect(CGRect(x: 2, y: 0, width: 0, height: 1)); $0.clip(using: .evenOdd) }, none)
        let apart = try context()
        for x in [1, 5] { apart.clip(to: CGRect(x: x, y: 0, width: 2, height: 2)) }
        XCTAssertTrue(apart.boundingBoxOfClipPath.isNull)
    }

    func testFillsAndClipsDropThePathThatWasBegun() throws {
        let rest = full(1, 1, 1, 1, 1, 1, 1, 1)
        for drop in [{ $0.fill(CGRect(x: 7, y: 0, width: 1, height: 1)) }, { $0.clip(to: CGRect(x: 0, y: 0, width: 8, height: 1)) }] as [(LoomDrawingContext) -> Void] {
            XCTAssertEqual(try filled(1) { $0.addRect(CGRect(x: 1, y: 0, width: 2, height: 1)); drop($0); $0.clip(using: .winding) }, [rest])
        }
    }

    func testAPathKeepsThePlaceWhereItWasBegun() throws {
        let context = try context(1)
        context.addRect(CGRect(x: 1, y: 0, width: 2, height: 1))
        context.saveGState()
        context.translateBy(x: 3, y: 0)
        context.restoreGState()
        context.translateBy(x: 3, y: 0)
        context.clip(using: .winding)
        XCTAssertEqual(context.boundingBoxOfClipPath, CGRect(x: -2, y: 0, width: 2, height: 1))
        context.fill(CGRect(x: -3, y: 0, width: 8, height: 1))
        XCTAssertEqual(try alphas(context), [full(0, 1, 1, 0, 0, 0, 0, 0)])
    }

    func testARestoredStateBringsBackTheClipTheColorAndTheScale() throws {
        let context = try context()
        context.saveGState()
        context.scaleBy(x: 2, y: 2)
        context.concatenate(CGAffineTransform(translationX: 1, y: 0))
        context.setFillColor(LoomColor(red: 1, green: 0, blue: 0, alpha: 0.5))
        context.clip(to: CGRect(x: 0, y: 0, width: 1, height: 1))
        context.fill(page)
        XCTAssertEqual(try alphas(context), [full(0, 0, 0, 0, 0, 0, 0, 0), full(0, 0, 0, 0, 0, 0, 0, 0), [0, 0, 128, 128, 0, 0, 0, 0], [0, 0, 128, 128, 0, 0, 0, 0]])
        context.restoreGState()
        XCTAssertEqual(context.boundingBoxOfClipPath, page)
        context.fill(page)
        XCTAssertEqual(try alphas(context), [[Int]](repeating: full(1, 1, 1, 1, 1, 1, 1, 1), count: 4))
    }

    func testWithoutAntialiasingEveryTouchedPixelIsWhole() throws {
        for (from, to, row) in [(1.25, 3.25, full(0, 1, 1, 1, 0, 0, 0, 0)), (1.75, 3.75, full(0, 1, 1, 1, 0, 0, 0, 0)), (1.4, 1.6, full(0, 1, 0, 0, 0, 0, 0, 0))] {
            let rect = CGRect(x: from, y: 0, width: to - from, height: 1), context = try context(1)
            context.setShouldAntialias(false)
            context.fill(rect)
            XCTAssertEqual(try alphas(context), [row])
            XCTAssertEqual(try filled(1) { $0.setShouldAntialias(false); $0.clip(to: rect); $0.setShouldAntialias(true) }, [row])
            XCTAssertEqual(try filled(1) { $0.setShouldAntialias(false); $0.clip(to: [rect]); $0.setShouldAntialias(true) }, [row])
        }
    }

    func testTheContextCanRefuseAntialiasingWhateverTheStateAsks() throws {
        let rect = CGRect(x: 1.25, y: 0, width: 2, height: 1), context = try context(1)
        context.setAllowsAntialiasing(false)
        context.saveGState()
        context.fill(rect)
        XCTAssertEqual(try alphas(context), [full(0, 1, 1, 1, 0, 0, 0, 0)])
        context.setAllowsAntialiasing(true)
        context.restoreGState()
        context.fill(CGRect(x: 5.5, y: 0, width: 1, height: 1))
        XCTAssertEqual(try alphas(context), [[0, 255, 255, 255, 0, 128, 128, 0]])
    }

    func testAnImageKeepsWhatWasDrawnBeforeIt() throws {
        let context = try context(1)
        context.setFillColor(LoomColor(red: 1, green: 0.4, blue: 0, alpha: 1))
        context.fill(CGRect(x: 0, y: 0, width: 1, height: 1))
        let image = try XCTUnwrap(context.makeImage().flatMap { LoomPixelGrid($0) })
        context.fill(CGRect(x: 1, y: 0, width: 1, height: 1))
        XCTAssertEqual([image.bytes(0, 0), image.bytes(1, 0)], [SIMD4(0, 102, 255, 255), .zero])
        XCTAssertNil(LoomRasterSpace.context(width: 0, height: 4))
    }
}
#endif
