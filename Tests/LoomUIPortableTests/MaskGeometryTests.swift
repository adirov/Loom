import LoomCore
import XCTest

final class MaskGeometryTests: XCTestCase {
    func testACircleIsCenteredAndACapsuleFillsTheView() {
        XCTAssertEqual(LoomShapeMaskGeometry(circle: true, in: CGSize(width: 40, height: 20)).frame, CGRect(x: 10, y: 0, width: 20, height: 20))
        XCTAssertEqual(LoomShapeMaskGeometry(circle: true, in: CGSize(width: 10, height: 25)).frame, CGRect(x: 0, y: 7.5, width: 10, height: 10))
        XCTAssertEqual(LoomShapeMaskGeometry(circle: true, in: CGSize(width: 10, height: 25)).radius, 5)
        let capsule = LoomShapeMaskGeometry(circle: false, in: CGSize(width: 40, height: 20))
        XCTAssertEqual(capsule.frame, CGRect(x: 0, y: 0, width: 40, height: 20))
        XCTAssertEqual(capsule.radius, 10)
        XCTAssertEqual(LoomShapeMaskGeometry(circle: true, in: .zero).radius, 0)
    }
}
