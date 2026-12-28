import LoomGeometry
import XCTest

final class UniformScaleTests: XCTestCase {
    func testUniformScaleAcceptsSquareZoomAndPixelSnap() {
        XCTAssertTrue(LoomUniformScale.isUniform(from: LoomSize(width: 200, height: 200), to: LoomSize(width: 80, height: 80)))
        XCTAssertTrue(LoomUniformScale.isUniform(from: LoomSize(width: 179, height: 178.5), to: LoomSize(width: 89.5, height: 89)))
        XCTAssertFalse(LoomUniformScale.isUniform(from: LoomSize(width: 100, height: 40), to: LoomSize(width: 100, height: 80)))
        XCTAssertFalse(LoomUniformScale.isUniform(from: LoomSize(width: 100, height: 100), to: LoomSize(width: 50, height: 80)))
        XCTAssertFalse(LoomUniformScale.isUniform(from: LoomSize(width: 0, height: 10), to: LoomSize(width: 10, height: 10)))
    }

    func testUniformScaleUsesRelativeToleranceInEitherDirection() {
        let large = LoomSize(width: 2000, height: 2000)
        for small in [LoomSize(width: 20, height: 10), LoomSize(width: 20, height: 19.4)] {
            XCTAssertFalse(LoomUniformScale.isUniform(from: small, to: large))
            XCTAssertFalse(LoomUniformScale.isUniform(from: large, to: small))
        }
        for small in [LoomSize(width: 20, height: 20), LoomSize(width: 20, height: 19.8)] {
            XCTAssertTrue(LoomUniformScale.isUniform(from: small, to: large))
            XCTAssertTrue(LoomUniformScale.isUniform(from: large, to: small))
        }
        let exact = LoomSize(width: 10, height: 10)
        let near = LoomSize(width: 10, height: 9.9)
        XCTAssertTrue(LoomUniformScale.isUniform(from: exact, to: large, tolerance: 0))
        XCTAssertFalse(LoomUniformScale.isUniform(from: near, to: large, tolerance: 0))
        XCTAssertTrue(LoomUniformScale.isUniform(from: near, to: large, tolerance: 0.02))
        XCTAssertFalse(LoomUniformScale.isUniform(from: near, to: large, tolerance: 0.005))
        for invalid in [LoomSize(width: 0, height: 10), LoomSize(width: .infinity, height: 10), LoomSize(width: .nan, height: 10)] {
            XCTAssertFalse(LoomUniformScale.isUniform(from: invalid, to: large))
            XCTAssertFalse(LoomUniformScale.isUniform(from: large, to: invalid))
        }
    }

    func testFlipMapsNewCornersOntoTheOldFrame() {
        let old = LoomRect(x: 10, y: 20, width: 120, height: 120)
        let new = LoomRect(x: 40, y: 70, width: 48, height: 48)
        let corners = [
            LoomPoint(x: new.minX, y: new.minY),
            LoomPoint(x: new.maxX, y: new.minY),
            LoomPoint(x: new.minX, y: new.maxY),
            LoomPoint(x: new.maxX, y: new.maxY),
            LoomPoint(x: new.midX, y: new.midY)
        ]
        let expected = [
            LoomPoint(x: old.minX, y: old.minY),
            LoomPoint(x: old.maxX, y: old.minY),
            LoomPoint(x: old.minX, y: old.maxY),
            LoomPoint(x: old.maxX, y: old.maxY),
            LoomPoint(x: old.midX, y: old.midY)
        ]
        for (point, want) in zip(corners, expected) {
            let mapped = try! XCTUnwrap(LoomUniformScale.maps(point, from: new, to: old))
            XCTAssertEqual(mapped.x, want.x, accuracy: 0.0001)
            XCTAssertEqual(mapped.y, want.y, accuracy: 0.0001)
        }
    }

    func testFlipFromAMidZoomFrameKeepsTheCurrentVisual() {
        let mid = LoomRect(x: 16, y: 18, width: 90, height: 90)
        let end = LoomRect(x: 30, y: 44, width: 60, height: 60)
        let mapped = try! XCTUnwrap(LoomUniformScale.maps(LoomPoint(x: end.minX, y: end.minY), from: end, to: mid))
        XCTAssertEqual(mapped.x, mid.minX, accuracy: 0.0001)
        XCTAssertEqual(mapped.y, mid.minY, accuracy: 0.0001)
        XCTAssertTrue(LoomUniformScale.framesMatch(mid, mid))
        XCTAssertFalse(LoomUniformScale.framesMatch(mid, end))
    }

    func testNonUniformFramesStillProduceAFiniteFlip() {
        let old = LoomRect(x: 0, y: 0, width: 80, height: 20)
        let new = LoomRect(x: 4, y: 6, width: 40, height: 20)
        let transform = try! XCTUnwrap(LoomUniformScale.flip(from: old, to: new))
        XCTAssertEqual(transform.a, 2, accuracy: 0.0001)
        XCTAssertEqual(transform.d, 1, accuracy: 0.0001)
        XCTAssertFalse(LoomUniformScale.isUniform(from: old.size, to: new.size))
    }

    func testCornerRadiusCompensationKeepsTheVisual() {
        XCTAssertEqual(LoomUniformScale.modelRadius(visual: 8, scale: 2), 4)
    }

    func testDegenerateSizesRejectFlip() {
        XCTAssertNil(LoomUniformScale.flip(from: LoomRect(x: 0, y: 0, width: 0, height: 10), to: LoomRect(x: 0, y: 0, width: 10, height: 10)))
        XCTAssertNil(LoomUniformScale.maps(LoomPoint(x: 1, y: 1), from: LoomRect(x: 0, y: 0, width: 10, height: 10), to: .zero))
    }
}
