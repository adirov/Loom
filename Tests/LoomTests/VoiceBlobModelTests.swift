import Foundation
@testable import LoomCore
import XCTest

private extension VoiceBlob {
    struct Shape {
        let scale: CGFloat
        let opacity: Double
        let outline: LoomVoiceBlobOutline?
    }

    func shapes(at time: Double) -> [Shape] {
        XCTAssertTrue(sample(time))
        var shapes: [Shape] = []
        waves { scale, opacity, points in
            shapes.append(Shape(scale: CGFloat(scale), opacity: opacity, outline: LoomVoiceBlobOutline(points)))
        }
        if circle > 0 { shapes.append(Shape(scale: CGFloat(circle), opacity: 1, outline: nil)) }
        return shapes
    }

    func isMoving(at time: Double) -> Bool {
        XCTAssertTrue(sample(time))
        XCTAssertTrue(wake == 0 || wake == VoiceBlob.frame)
        return wake > 0
    }
}

final class VoiceBlobModelTests: XCTestCase {
    func testInterpolatedOutlinesMatchTheShorterPointList() {
        let a = [CGPoint(x: -1, y: 1), CGPoint(x: 4, y: -2), CGPoint(x: 4, y: 3), CGPoint(x: 1, y: 2)]
        let b = [CGPoint(x: 2, y: 3), CGPoint(x: -3, y: 0), CGPoint(x: 5, y: 2)]
        for count in 0...a.count {
            let points = Array(a.prefix(count))
            for t: CGFloat in [0, 0.125, 0.5, 0.9, 1] {
                let expected = LoomVoiceBlobGeometry.outline(LoomVoiceBlobGeometry.lerp(points, b, t))
                let interpolated = (0..<min(count, b.count)).map { i in
                    CGPoint(x: points[i].x + (b[i].x - points[i].x) * t, y: points[i].y + (b[i].y - points[i].y) * t)
                }
                XCTAssertEqual(LoomVoiceBlobGeometry.outline(interpolated), expected)
            }
        }
    }

    func testAnAnimatedOutlineFollowsTheMorphThroughAStop() throws {
        var blob = model(71)
        let size = CGSize(width: 64, height: 48)
        update(&blob, 0, animated: false, size: size)
        XCTAssertTrue(outlines(blob, 0).isEmpty)
        update(&blob, 1, size: size)
        for t in [0.9, 1, 1.05, 1.25, 2] {
            let shown = try XCTUnwrap(outlines(blob, t).first ?? nil)
            let points = [shown.start] + shown.curves.dropLast().map(\.end)
            XCTAssertEqual(shown, LoomVoiceBlobGeometry.outline(points))
        }
        let stopped = outlines(blob, 1.25)
        update(&blob, 1.25, animated: false, size: size)
        XCTAssertEqual(outlines(blob, 5), stopped)
    }

    func testOutlineUsesBothAdjacentLengthsAndClosesTheLastEdge() {
        let points = [CGPoint.zero, CGPoint(x: 3, y: 0), CGPoint(x: 3, y: 4)]
        let outline = LoomVoiceBlobGeometry.outline(points)
        XCTAssertEqual(outline.curves.map(\.end), [points[1], points[2], points[0]])
        for (i, curve) in outline.curves.enumerated() {
            let start = points[i], end = curve.end
            let length = hypot(end.x - start.x, end.y - start.y) * (4 / 3) * tan(.pi / 16) / sin(.pi / 8) / 2
            XCTAssertEqual(hypot(curve.control1.x - start.x, curve.control1.y - start.y), length, accuracy: 1e-10)
            XCTAssertEqual(hypot(curve.control2.x - end.x, curve.control2.y - end.y), length, accuracy: 1e-10)
        }
        XCTAssertTrue(LoomVoiceBlobGeometry.outline([]).curves.isEmpty)
        let single = LoomVoiceBlobGeometry.outline([points[1]])
        XCTAssertEqual(single.curves.map(\.end), [points[1]])
        XCTAssertEqual(LoomVoiceBlobGeometry.lerp(points, [.zero], 0.5), [.zero])
    }

    private let size = CGSize(width: 100, height: 100)
    private let frame = 1.0 / 60
    private let circle = Value.list([.list([.double(0.5), .double(1)]), .list([.double(0), .double(0)]), .list([.double(0), .double(0)])])

    private func model(_ seed: UInt64 = 7) -> VoiceBlob { VoiceBlob(serial: seed) }

    private func update(_ model: inout VoiceBlob, _ time: Double, level: Double = 0, max: Double = 1, animated: Bool = true, blobs: Value = .null, size: CGSize? = nil, reduceMotion: Bool = false) {
        XCTAssertTrue(model.update(level: level, max: max, animated: animated, ranges: blobs, size: size ?? self.size, reduceMotion: reduceMotion, at: time))
    }

    private func outlines(_ model: VoiceBlob, _ time: Double) -> [LoomVoiceBlobOutline?] { model.shapes(at: time).map(\.outline) }

    func testRangesFallBackToTheDefaults() {
        func limits(_ ranges: Value) -> ([VoiceBlob.Shape], [VoiceBlob.Shape]) {
            var blob = model()
            update(&blob, 0, blobs: ranges)
            let low = blob.shapes(at: 1)
            update(&blob, 2, level: 1, blobs: ranges)
            return (low, blob.shapes(at: 100))
        }
        let (plain, high) = limits(.null)
        XCTAssertEqual(plain.map(\.scale), [0.8, 0.7])
        XCTAssertEqual(high.map(\.scale), [0.9, 0.8])
        XCTAssertEqual(plain.map(\.opacity), [0.15, 0.3])
        XCTAssertTrue(plain.allSatisfy { $0.outline != nil })
        let (partial, full) = limits(.list([.list([.double(0.4)]), .list([]), .list([.double(0.5), .double(0.6)])]))
        XCTAssertEqual(partial.map(\.scale), [0.5, 0.7, 0.4])
        XCTAssertEqual(full.map(\.scale), [0.6, 0.8, 0.4])
        XCTAssertEqual(partial.map(\.opacity), [0.15, 0.3, 1])
        XCTAssertEqual(partial.map { $0.outline == nil }, [false, false, true])
    }

    func testTheSameSeedAndClockGiveTheSameShapes() {
        var first = model(), second = model(), other = model(9)
        for tick in 0 ... 120 {
            let time = Double(tick) * frame, level = Double(tick % 10) / 10
            update(&first, time, level: level)
            update(&second, time, level: level)
            update(&other, time, level: level)
            XCTAssertEqual(outlines(first, time), outlines(second, time))
            XCTAssertEqual(first.shapes(at: time).map(\.scale), second.shapes(at: time).map(\.scale))
        }
        XCTAssertEqual(outlines(first, 2).count, 2)
        XCTAssertNotEqual(outlines(first, 2), outlines(other, 2))
    }

    func testTheOutlineIsClosedAndStaysInsideTheView() throws {
        var blob = model()
        for tick in 0 ... 300 {
            let time = Double(tick) * frame
            update(&blob, time, level: 1)
            for shape in blob.shapes(at: time) {
                let outline = try XCTUnwrap(shape.outline)
                XCTAssertEqual(outline.curves.count, 8)
                XCTAssertEqual(outline.curves.last?.end, outline.start)
                for curve in outline.curves {
                    let radius = hypot(curve.end.x, curve.end.y)
                    XCTAssertGreaterThan(radius, 40)
                    XCTAssertLessThanOrEqual(radius, 50.001)
                }
            }
        }
    }

    func testTheMorphIsContinuousAcrossCycles() throws {
        var blob = model()
        update(&blob, 0, level: 1)
        var last = try XCTUnwrap(outlines(blob, 0)[0])
        let first = last
        for tick in 1 ... 600 {
            let time = Double(tick) / 600
            update(&blob, time, level: 1)
            let next = try XCTUnwrap(outlines(blob, time)[0])
            XCTAssertLessThan(hypot(next.start.x - last.start.x, next.start.y - last.start.y), 2.5)
            last = next
        }
        XCTAssertNotEqual(first, last)
    }

    func testTheRingsSpringInAndBack() {
        var blob = model()
        update(&blob, 10)
        XCTAssertEqual(blob.shapes(at: 10).map(\.scale), [0.8 * 0.1, 0.7 * 0.1] as [CGFloat])
        XCTAssertGreaterThan(blob.shapes(at: 10.3)[0].scale, 0.8)
        XCTAssertEqual(blob.shapes(at: 10.7).map(\.scale), [0.8, 0.7] as [CGFloat])
        update(&blob, 20, animated: false)
        XCTAssertEqual(blob.shapes(at: 20).map(\.scale), [0.8, 0.7])
        let frozen = outlines(blob, 20)
        XCTAssertTrue(blob.isMoving(at: 20.5))
        XCTAssertFalse(blob.isMoving(at: 20.7))
        for (scale, expected) in zip(blob.shapes(at: 20.7).map(\.scale), [0.08, 0.07]) { XCTAssertEqual(scale, expected, accuracy: 1e-9) }
        XCTAssertEqual(outlines(blob, 25), frozen)
    }

    func testTheLevelIsSmoothedPerFrameAndSettles() {
        var blob = model()
        update(&blob, 0, level: 0, max: 2, blobs: circle)
        XCTAssertEqual(blob.shapes(at: 0).map(\.scale), [0.5])
        XCTAssertFalse(blob.isMoving(at: 0))
        update(&blob, 1, level: 2, max: 2, blobs: circle)
        XCTAssertEqual(blob.shapes(at: 1)[0].scale, 0.5, accuracy: 1e-9)
        XCTAssertEqual(blob.shapes(at: 1 + frame)[0].scale, 0.55, accuracy: 1e-9)
        XCTAssertEqual(blob.shapes(at: 1 + 2 * frame)[0].scale, 0.595, accuracy: 1e-9)
        XCTAssertTrue(blob.isMoving(at: 2))
        XCTAssertFalse(blob.isMoving(at: 2.2))
        XCTAssertEqual(blob.shapes(at: 2.2)[0].scale, 1, accuracy: 0.001)
    }

    func testAnIdleBlobKeepsItsLevelAndNeedsNoFrames() {
        var blob = model()
        update(&blob, 0, level: 1, animated: false)
        XCTAssertTrue(blob.shapes(at: 0).isEmpty)
        XCTAssertFalse(blob.isMoving(at: 0))
        update(&blob, 1, level: 1, animated: false, blobs: circle)
        XCTAssertEqual(blob.shapes(at: 1).map(\.scale), [0.5])
        XCTAssertFalse(blob.isMoving(at: 1))
        update(&blob, 2, level: 1, blobs: circle)
        update(&blob, 2 + frame, level: 1, animated: false, blobs: circle)
        update(&blob, 3, level: 0, animated: false, blobs: circle)
        XCTAssertFalse(blob.isMoving(at: 3))
        XCTAssertEqual(blob.shapes(at: 3)[0].scale, 0.55, accuracy: 1e-9)
        update(&blob, 4, level: 0, blobs: circle)
        XCTAssertEqual(blob.shapes(at: 4 + frame)[0].scale, 0.545, accuracy: 1e-9)
    }

    func testALongPauseResumesFromTheCurrentTime() {
        var blob = model()
        update(&blob, 0)
        update(&blob, 1_000_000)
        XCTAssertTrue(blob.isMoving(at: 1_000_000))
        let shape = outlines(blob, 1_000_000)
        update(&blob, 1_000_000 + 0.1)
        XCTAssertNotEqual(outlines(blob, 1_000_000 + 0.1), shape)
    }

    func testReducedMotionShowsAStillShape() {
        var blob = model()
        update(&blob, 0, level: 0.2, reduceMotion: true)
        let shape = outlines(blob, 0)
        XCTAssertEqual(blob.shapes(at: 0).map(\.scale), [0.8, 0.7])
        XCTAssertFalse(blob.isMoving(at: 0))
        update(&blob, 5, level: 1, reduceMotion: true)
        XCTAssertEqual(outlines(blob, 5), shape)
        XCTAssertEqual(blob.shapes(at: 5).map(\.scale), [0.8, 0.7])
        update(&blob, 6, level: 1, animated: false, reduceMotion: true)
        for (scale, expected) in zip(blob.shapes(at: 6).map(\.scale), [0.08, 0.07]) { XCTAssertEqual(scale, expected, accuracy: 1e-9) }
        XCTAssertFalse(blob.isMoving(at: 6))
        update(&blob, 7, level: 1)
        XCTAssertTrue(blob.isMoving(at: 7))
        update(&blob, 8, level: 1, reduceMotion: true)
        XCTAssertFalse(blob.isMoving(at: 8))
        XCTAssertEqual(blob.shapes(at: 8).map(\.scale), [0.8, 0.7])
    }

    func testReducedMotionFollowsTheViewSize() throws {
        var blob = model()
        update(&blob, 0, reduceMotion: true)
        update(&blob, 1, size: CGSize(width: 50, height: 50), reduceMotion: true)
        let start = try XCTUnwrap(outlines(blob, 1)[0]).start
        XCTAssertLessThanOrEqual(hypot(start.x, start.y), 25.001)
    }

    func testChangingOnlyTheMaximumRetargetsFromTheCurrentScale() {
        var blob = model()
        update(&blob, 0, level: 1, max: 1, blobs: circle)
        update(&blob, 2, level: 1, max: 2, blobs: circle)
        XCTAssertEqual(blob.shapes(at: 2)[0].scale, 1, accuracy: 0.001)
        XCTAssertTrue(blob.isMoving(at: 2))
        XCTAssertEqual(blob.shapes(at: 4)[0].scale, 0.75, accuracy: 0.001)
        XCTAssertFalse(blob.isMoving(at: 4))
    }

    func testWavesThatShrinkToZeroSleepAndWakeOnTheNextReading() {
        var blob = model()
        let waves = Value.list([.list([.int(0), .int(0)]), .list([.int(0), .int(1)]), .list([.int(0), .int(1)])])
        update(&blob, 0, blobs: waves)
        XCTAssertFalse(blob.isMoving(at: 0))
        update(&blob, 1, level: 1, blobs: waves)
        XCTAssertTrue(blob.isMoving(at: 1))
        XCTAssertEqual(blob.shapes(at: 1.5).filter { $0.scale > 0 }.count, 2)
        update(&blob, 2, blobs: waves)
        XCTAssertTrue(blob.isMoving(at: 2))
        XCTAssertFalse(blob.isMoving(at: 4))
        XCTAssertTrue(blob.shapes(at: 4).isEmpty)
        update(&blob, 5, level: 1, blobs: waves)
        XCTAssertTrue(blob.isMoving(at: 5))
    }
}
