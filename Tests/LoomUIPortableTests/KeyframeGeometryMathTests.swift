import XCTest
import LoomCore
@testable import LoomUI

final class KeyframeGeometryMathTests: XCTestCase {
    func testFoldsOffsetChecksMatchingMatrixCount() {
        var k = LoomKeyframes(values: ["x": [0, 10], "y": [0]], duration: 1, repeatCount: 1, autoreverse: false, delay: 0, timing: .named("linear"))
        k.lists["matrix"] = [.list([]), .list([])]
        XCTAssertTrue(LoomKeyframeGeometryMath.foldsOffset(k, "x"))
        XCTAssertFalse(LoomKeyframeGeometryMath.foldsOffset(k, "y"))
        XCTAssertFalse(LoomKeyframeGeometryMath.foldsOffset(k, "scale"))
    }

    func testMaskRectsStandardizesAndHandlesMalformedEntries() {
        var k = LoomKeyframes(values: [:], duration: 1, repeatCount: 1, autoreverse: false, delay: 0, timing: .named("linear"))
        k.lists["maskRect"] = [.list([.double(10), .double(20), .double(-5), .double(30)]), .list([.double(1)])]
        let rects = LoomKeyframeGeometryMath.maskRects(k)
        XCTAssertEqual(rects?.count, 2)
        XCTAssertEqual(rects?[0], CGRect(x: 5, y: 20, width: 5, height: 30))
        XCTAssertEqual(rects?[1], .zero)

        k.lists["maskRect"] = [.list([.double(0), .double(0), .double(10), .double(10)])]
        XCTAssertNil(LoomKeyframeGeometryMath.maskRects(k))
    }

    func testPolygonClipIdentityAndSingularMatrix() {
        let bounds = CGRect(x: 0, y: 0, width: 100, height: 50)
        let clipRect = CGRect(x: 10, y: 5, width: 40, height: 20)
        let pts = LoomKeyframeGeometryMath.polygon(clipRect, bounds: bounds, anchor: CGPoint(x: 50, y: 25), matrix: .identity)
        XCTAssertEqual(pts.count, 4)
        XCTAssertEqual(pts.map(\.x).min() ?? -1, 10, accuracy: 0.001)
        XCTAssertEqual(pts.map(\.x).max() ?? -1, 50, accuracy: 0.001)
        XCTAssertEqual(pts.map(\.y).min() ?? -1, 5, accuracy: 0.001)
        XCTAssertEqual(pts.map(\.y).max() ?? -1, 25, accuracy: 0.001)

        var singular = LoomPlanarMatrix.identity
        singular.m11 = 0
        XCTAssertTrue(LoomKeyframeGeometryMath.polygon(clipRect, bounds: bounds, anchor: CGPoint(x: 50, y: 25), matrix: singular).isEmpty)
    }

    func testPaddedVerticesShiftsAndPadsToLimit() {
        let empty = LoomKeyframeGeometryMath.paddedVertices([], origin: CGPoint(x: 10, y: 20))
        XCTAssertEqual(empty.count, LoomKeyframeGeometryMath.maxVertices)
        XCTAssertEqual(empty.first, .zero)

        let shifted = LoomKeyframeGeometryMath.paddedVertices([CGPoint(x: 15, y: 25), CGPoint(x: 30, y: 40)], origin: CGPoint(x: 10, y: 20), limit: 4)
        XCTAssertEqual(shifted, [CGPoint(x: 5, y: 5), CGPoint(x: 20, y: 20), CGPoint(x: 20, y: 20), CGPoint(x: 20, y: 20)])
    }

    func testConjugatedMatrixScalesAndConjugatesAroundPivot() {
        let identity = LoomKeyframeGeometryMath.conjugated(.identity, pivot: CGPoint(x: 10, y: 20), scaleX: 2, scaleY: 4)
        XCTAssertEqual(identity.m11, 1, accuracy: 1e-9)
        XCTAssertEqual(identity.m22, 1, accuracy: 1e-9)
        XCTAssertEqual(identity.m41, 0, accuracy: 1e-9)
        XCTAssertEqual(identity.m42, 0, accuracy: 1e-9)
        XCTAssertEqual(identity.m44, 1, accuracy: 1e-9)

        let translate = LoomPlanarMatrix(m11: 1, m12: 0, m14: 0, m21: 0, m22: 1, m24: 0, m41: 5, m42: 3, m44: 1)
        let scaled = LoomKeyframeGeometryMath.conjugated(translate, pivot: CGPoint(x: 10, y: 20), scaleX: 2, scaleY: 4)
        XCTAssertEqual(scaled.m41, 10, accuracy: 1e-9)
        XCTAssertEqual(scaled.m42, 12, accuracy: 1e-9)

        let scale2 = LoomPlanarMatrix(m11: 2, m12: 0, m14: 0, m21: 0, m22: 2, m24: 0, m41: 0, m42: 0, m44: 1)
        let aroundPivot = LoomKeyframeGeometryMath.conjugated(scale2, pivot: CGPoint(x: 10, y: 20), scaleX: 0, scaleY: 0)
        XCTAssertEqual(aroundPivot.m11, 2, accuracy: 1e-9)
        XCTAssertEqual(aroundPivot.m22, 2, accuracy: 1e-9)
        XCTAssertEqual(aroundPivot.m41, -10, accuracy: 1e-9)
        XCTAssertEqual(aroundPivot.m42, -20, accuracy: 1e-9)
    }

    func testConjugatedMatrixHandlesShearPerspectiveAndNegativeScale() {
        let matrix = LoomPlanarMatrix(
            m11: 1.5, m12: 0.25, m14: 0.002,
            m21: -0.5, m22: 2.0, m24: -0.004,
            m41: 8.0, m42: -12.0, m44: 1.25
        )
        let result = LoomKeyframeGeometryMath.conjugated(matrix, pivot: CGPoint(x: 10, y: -5), scaleX: -2, scaleY: 4)
        XCTAssertEqual(result.m11, 1.49, accuracy: 1e-9)
        XCTAssertEqual(result.m12, -0.495, accuracy: 1e-9)
        XCTAssertEqual(result.m14, -0.001, accuracy: 1e-9)
        XCTAssertEqual(result.m21, 0.24, accuracy: 1e-9)
        XCTAssertEqual(result.m22, 2.005, accuracy: 1e-9)
        XCTAssertEqual(result.m24, -0.001, accuracy: 1e-9)
        XCTAssertEqual(result.m41, -17.2, accuracy: 1e-9)
        XCTAssertEqual(result.m42, -39.275, accuracy: 1e-9)
        XCTAssertEqual(result.m44, 1.255, accuracy: 1e-9)
    }

    func testBatchMaskFramesMatchSingleFrameCalls() {
        let bounds = CGRect(x: 4, y: 8, width: 100, height: 60)
        let anchor = CGPoint(x: 54, y: 38)
        let tilted = LoomPlanarMatrix(
            m11: 0.8, m12: 0.1, m14: 0.001,
            m21: -0.2, m22: 0.7, m24: -0.0014,
            m41: 12, m42: -6, m44: 1
        )
        let singular = LoomPlanarMatrix(
            m11: 0, m12: 0, m14: 0,
            m21: 0, m22: 1, m24: 0,
            m41: 0, m42: 0, m44: 1
        )
        let rects = [
            CGRect(x: 10, y: 12, width: 40, height: 24),
            CGRect(x: -1000, y: 30, width: 2000, height: 1000),
            CGRect(x: 500, y: 500, width: 20, height: 20)
        ]
        let matrices = [LoomPlanarMatrix.identity, tilted, singular]
        var rings: [[CGPoint]] = []
        LoomKeyframeGeometryMath.forEachMaskFrame(rects, bounds: bounds, anchor: anchor, matrices: matrices, origin: bounds.origin) { ring in
            rings.append(ring)
        }
        XCTAssertEqual(rings.count, rects.count)
        for index in rects.indices {
            let expected = LoomKeyframeGeometryMath.paddedVertices(
                LoomKeyframeGeometryMath.polygon(rects[index], bounds: bounds, anchor: anchor, matrix: matrices[index]),
                origin: bounds.origin
            )
            XCTAssertEqual(rings[index], expected)
        }
        var shared: [[CGPoint]] = []
        LoomKeyframeGeometryMath.forEachMaskFrame(rects, bounds: bounds, anchor: anchor, matrices: [tilted], origin: bounds.origin) { ring in
            shared.append(ring)
        }
        XCTAssertEqual(shared.count, rects.count)
        for index in rects.indices {
            let expected = LoomKeyframeGeometryMath.paddedVertices(
                LoomKeyframeGeometryMath.polygon(rects[index], bounds: bounds, anchor: anchor, matrix: tilted),
                origin: bounds.origin
            )
            XCTAssertEqual(shared[index], expected)
        }
    }
}
