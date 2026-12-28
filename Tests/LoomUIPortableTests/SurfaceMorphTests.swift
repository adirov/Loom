import CoreGraphics
import LoomCore
import XCTest

final class SurfaceMorphTests: XCTestCase {
    private func morph(presented: Bool = false) -> LoomMorph {
        LoomMorph(source: CGRect(x: 314, y: 278, width: 54, height: 54), destination: CGRect(x: 118, y: 278, width: 250, height: 230),
                  destinationRadius: 32, presented: presented)
    }

    func testOneLargeStepEndsWhereManySmallStepsDo() {
        var once = morph(), often = morph()
        once.setPresented(true)
        often.setPresented(true)
        once.advance(by: 0.25)
        for _ in 0..<250 { often.advance(by: 0.001) }
        XCTAssertEqual(once.frame.progress, often.frame.progress, accuracy: 1e-9)
        XCTAssertEqual(once.frame.shape.radius, often.frame.shape.radius, accuracy: 1e-9)
        XCTAssertEqual(once.frame.outlineBlur, often.frame.outlineBlur, accuracy: 1e-9)
        XCTAssertEqual(once.frame.lensDepth, often.frame.lensDepth, accuracy: 1e-9)
    }

    func testOpeningAndClosingRestOnTheDestinationAndTheSource() {
        var value = morph()
        value.setPresented(true)
        value.advance(by: 3)
        XCTAssertTrue(value.isAtRest)
        XCTAssertEqual(value.frame.shape.rect.minX, 118, accuracy: 0.01)
        XCTAssertEqual(value.frame.shape.size.height, 230, accuracy: 0.01)
        XCTAssertEqual(value.frame.shape.radius, 32, accuracy: 0.01)
        XCTAssertEqual(value.frame.outlineBlur, 0, accuracy: 0.01)
        value.setPresented(false)
        value.advance(by: 3)
        XCTAssertTrue(value.isAtRest)
        XCTAssertEqual(value.frame.shape.size.width, 27, accuracy: 0.01)
        XCTAssertEqual(value.frame.source.rect.minX, 314, accuracy: 0.01)
        XCTAssertEqual(value.frame.source.size.width, 54, accuracy: 0.01)
    }

    func testElevationIsFullWhilePresentedAndFadesOnDismiss() {
        var morph = LoomMorph(source: CGRect(x: 314, y: 278, width: 54, height: 54), destination: CGRect(x: 118, y: 278, width: 250, height: 230), destinationRadius: 32)
        XCTAssertEqual(morph.frame.elevation, 0)
        morph.setPresented(true)
        XCTAssertEqual(morph.frame.elevation, 1)
        morph.advance(by: 2)
        morph.setPresented(false)
        XCTAssertEqual(morph.frame.elevation, 1, accuracy: 1e-9)
        morph.advance(by: 0.09)
        XCTAssertEqual(morph.frame.elevation, 0.5, accuracy: 0.15)
        morph.advance(by: 1)
        XCTAssertEqual(morph.frame.elevation, 0, accuracy: 0.01)
    }

    func testContentIsPinnedToTheTopOfItsShapeAndMagnifiedAboutItsCentre() {
        var value = morph()
        value.setPresented(true)
        value.advance(by: 0.1)
        let frame = value.frame, shape = frame.shape
        XCTAssertGreaterThan(frame.lensScale, 1.2)
        let center = frame.contentCenter(in: shape, height: 230)
        XCTAssertEqual(center.x, shape.center.x)
        XCTAssertEqual(Double(center.y) - 230 * shape.scale * frame.lensScale / 2,
                       Double(shape.center.y) - Double(shape.size.height) / 2 * frame.lensScale, accuracy: 1e-9)
        value.advance(by: 3)
        XCTAssertEqual(value.frame.contentCenter(in: value.frame.shape, height: 230).y, value.frame.shape.center.y, accuracy: 0.01)
    }

    func testAReversalContinuesFromTheShownShape() {
        var value = morph()
        value.setPresented(true)
        value.advance(by: 0.1)
        let shown = value.frame
        value.setPresented(false)
        let reversed = value.frame
        XCTAssertEqual(reversed.shape.center.x, shown.shape.center.x, accuracy: 1e-9)
        XCTAssertEqual(reversed.shape.size.width, shown.shape.size.width, accuracy: 1e-9)
        XCTAssertEqual(reversed.shape.radius, shown.shape.radius, accuracy: 1e-9)
    }

    func testReopeningMidCloseGoesBackToACircleWithoutAJump() {
        for closed in [0.114, 0.171, 0.25] {
            var value = morph()
            value.setPresented(true)
            value.advance(by: 3)
            value.setPresented(false)
            value.advance(by: closed)
            let shown = value.frame.shape
            value.setPresented(true)
            XCTAssertEqual(value.frame.shape.radius, shown.radius, accuracy: 1e-9)
            value.advance(by: 0.1)
            let size = value.frame.shape.size
            XCTAssertEqual(value.frame.shape.radius, Double(min(size.width, size.height)) / 2, accuracy: 0.5, "closed for \(closed) s")
        }
    }
}
