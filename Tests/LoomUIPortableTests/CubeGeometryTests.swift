import XCTest
import LoomCore
import LoomGeometry
@testable import LoomUI

final class CubeGeometryTests: XCTestCase {
    func testFaceTransformIdentityForFrontAndRotatedForBack() {
        XCTAssertEqual(LoomCubeGeometry.faceTransform(index: 0, width: 200, direction: 1), .identity)
        XCTAssertEqual(LoomCubeGeometry.faceTransform(index: 0, width: 200, direction: -1), .identity)

        let right = LoomCubeGeometry.faceTransform(index: 1, width: 200, direction: 1)
        XCTAssertEqual(right.m11, 0, accuracy: 1e-6)
        XCTAssertEqual(right.m33, 0, accuracy: 1e-6)
        XCTAssertEqual(right.m13, 1, accuracy: 1e-6)

        let left = LoomCubeGeometry.faceTransform(index: 1, width: 200, direction: -1)
        XCTAssertEqual(left.m11, 0, accuracy: 1e-6)
        XCTAssertEqual(left.m33, 0, accuracy: 1e-6)
        XCTAssertEqual(left.m13, -1, accuracy: 1e-6)
    }

    func testSublayerTransformStartsAtPerspectiveAndMovesWithProgress() {
        let start = LoomCubeGeometry.sublayerTransform(progress: 0, direction: 1, half: 100)
        XCTAssertEqual(start, LoomCubeGeometry.perspective)

        let halfTurn = LoomCubeGeometry.sublayerTransform(progress: 1, direction: 1, half: 100)
        XCTAssertEqual(halfTurn.m14, -LoomCubeGeometry.perspective.m34, accuracy: 1e-9)
        XCTAssertEqual(halfTurn.m34, 0, accuracy: 1e-9)
        XCTAssertEqual(halfTurn.m41, 100, accuracy: 1e-6)
        XCTAssertEqual(halfTurn.m43, -100, accuracy: 1e-6)
        XCTAssertEqual(halfTurn.m44, 1 + 100.0 / 3500.0, accuracy: 1e-9)
    }

    func testPivotedNoOpAtZeroAndShiftsTranslationAroundPivot() {
        let base = LoomTransform3D.identity.scaledBy(x: 2, y: 2, z: 1)
        XCTAssertEqual(LoomCubeGeometry.pivoted(base, dx: 0, dy: 0), base)

        let pivoted = LoomCubeGeometry.pivoted(base, dx: 10, dy: -5)
        XCTAssertEqual(pivoted.m41, -10, accuracy: 1e-6)
        XCTAssertEqual(pivoted.m42, 5, accuracy: 1e-6)
    }

    func testFaceTransformMatchesState() throws {
        let state = try XCTUnwrap(LoomCubeState(.record([
            "progress": .double(0.5),
            "direction": .string("left"),
            "box": .list([.double(10), .double(20), .double(100), .double(60)]),
        ])))
        let combined = LoomCubeGeometry.transform(state: state, face: 0, at: 0, in: CGRect(x: 10, y: 20, width: 100, height: 60))
        XCTAssertEqual(combined.m34, LoomCubeGeometry.perspective.m34, accuracy: 1e-9)
    }
}
