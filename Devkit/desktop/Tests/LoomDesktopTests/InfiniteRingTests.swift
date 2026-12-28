@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class InfiniteRingTests: XCTestCase {
    private let frame = 1.0 / 60

    private func stage(_ rings: String...) throws -> PaintStage {
        try PaintStage("state progress = nil\nZStack(alignment: .topLeading) { \(rings.joined(separator: "; ")) }.frame(width: 100, height: 100)", CGSize(width: 100, height: 100))
    }

    private func ring(_ progress: String, _ arguments: String = ", lineWidth: 8", width: Int = 100, height: Int = 100) -> String {
        "InfiniteProgress(\(progress)\(arguments)).color(\"#ff0000\").frame(width: \(width), height: \(height))"
    }

    private func isRed(_ picture: TestPNG.Picture, _ x: Double, _ y: Double) -> Bool {
        let color = picture.rgb(Int(x), Int(y))
        return color.r > 150 && color.g < 110 && color.b < 110
    }

    private func arc(_ picture: Data, center: CGPoint = CGPoint(x: 50, y: 50), radius: Double = 46, width: Double = 8) throws -> (from: Double, length: Double) {
        let picture = try XCTUnwrap(TestPNG.decode(picture))
        let red = (0..<720).map { step in
            let angle = (Double(step) / 2 - 90) * .pi / 180
            return isRed(picture, Double(center.x) + cos(angle) * radius, Double(center.y) + sin(angle) * radius)
        }
        guard let gap = red.firstIndex(of: false) else { return (0, 360) }
        guard let first = (gap..<gap + 720).first(where: { red[$0 % 720] }) else { return (0, 0) }
        let cap = asin(width / 4 / radius) * 360 / .pi
        return ((Double(first) / 2 + cap).truncatingRemainder(dividingBy: 360), Double(red.filter { $0 }.count) / 2 - 2 * cap)
    }

    private func check(_ shown: (from: Double, length: Double), _ from: Double, _ length: Double, _ message: String, within slack: Double = 3, line: UInt = #line) {
        XCTAssertEqual(shown.from, from, accuracy: slack, message, line: line)
        XCTAssertEqual(shown.length, length, accuracy: slack * 2, message, line: line)
    }

    func testTheEndlessArcGrowsAndShrinksAsOnTheMac() throws {
        for (time, from, length) in [(0.6, 357.5, 85.1), (0.9, 69.0, 194.9), (1.5, 334.6, 238.6), (1.8, 167.9, 117.4), (3, 213.2, 58.4)] {
            check(try arc(try stage(ring("nil")).shot(0, time)), from, length, "\(time)")
        }
        XCTAssertEqual(try arc(try stage(ring("nil")).shot(0, 1.25)).length, 360)
        for time in [0, 2.5] { XCTAssertEqual(try arc(try stage(ring("nil")).shot(0, time)).length, 0, "\(time)") }
    }

    func testANewFractionGlidesFromTheOneThatIsShown() throws {
        func shown(_ time: Double) throws -> (from: Double, length: Double) {
            let stage = try stage(ring("progress"))
            stage.before = { [weak stage] in
                if $0 == 0 { stage?.session.runtime.set("progress", .double(0.4)) }
                if $0 == 1 { stage?.session.runtime.set("progress", .double(0.6)) }
            }
            return try arc(time < 1 ? try stage.shot(0, time) : try stage.shot(0, 1, time))
        }
        check(try shown(0.3), 285.3, 86.2, "from nothing")
        check(try shown(0.8), 45.2, 144, "at the first fraction")
        check(try shown(1.1), 117.2, 180, "half of the way")
        check(try shown(1.3), 165.2, 216, "at the second fraction")
    }

    func testTheRingTakesItsLineAndInsetFromTheView() throws {
        func left(_ ring: String, row: Double) throws -> [Int?] {
            let picture = try XCTUnwrap(TestPNG.decode(try stage(ring).shot(0, 1))), red = (0..<40).filter { isRed(picture, Double($0), row) }
            return [red.first, red.last]
        }
        XCTAssertEqual(try left(ring("1", "", width: 80, height: 80), row: 40), [3, 5])
        XCTAssertEqual(try left(ring("1", ", lineWidth: 10, inset: 20"), row: 50), [10, 19])
    }

    func testARingAsksForFramesOnlyWhileItMovesInSight() throws {
        func wakes(_ ring: String, _ times: Double..., still: Bool = false) throws -> [Double?] {
            let stage = try stage(ring)
            stage.painter.reducesMotion = still
            return times.map { stage.frame($0) ?? stage.painter.paced }
        }
        let turning = try stage(ring("nil")), gliding = try stage(ring("0.4"))
        XCTAssertEqual([turning.frame(0), turning.frame(60)], [nil, nil], "it turns for ever, at its own pace")
        XCTAssertEqual([gliding.frame(0), gliding.frame(60)], [frame, nil], "only the way to a new fraction takes every frame of the display")
        XCTAssertEqual(try wakes(ring("nil"), 0, 1.25, 60), [frame, frame, frame])
        XCTAssertEqual(try wakes(ring("nil"), 0, 1.25, 60, still: true), [frame, frame, frame])
        XCTAssertEqual(try wakes(ring("0.4"), 0, 60), [frame, frame])
        XCTAssertEqual(try wakes(ring("1"), 0, 0.6, 0.7), [frame, frame, nil])
        XCTAssertEqual(try wakes(ring("nil", ", inset: 100"), 0, 1), [nil, nil])
        XCTAssertEqual(try wakes(ring("0"), 0, 1), [nil, nil])
        XCTAssertEqual(try wakes(ring("nil") + ".offset(y: 90)", 0, 1), [frame, frame])
        XCTAssertEqual(try wakes(ring("nil") + ".offset(y: 110)", 0, 1), [nil, nil])
        XCTAssertEqual(try wakes(ring("nil") + ".hidden(true)", 0, 1), [nil, nil])
        XCTAssertEqual(try wakes(ring("nil") + ".speed(0)", 0, 1), [nil, nil])
    }

    func testTheHostTurnsTheRingWithoutTheScreen() throws {
        hold(RenderWindows.parts, [:]) { RenderWindows.parts = $0 }
        let stage = try stage(ring("nil"))
        _ = try stage.shot(0, 0.6)
        XCTAssertEqual([stage.painter.wake, stage.painter.paced], [nil, nil])
        let step = try XCTUnwrap(RenderWindows.parts.values.first?.max { $0.key < $1.key }?.value)
        check(try arc(try paintedData(stage.size) { _ in XCTAssertEqual(step(0.3), self.frame) }), 69, 194.9, "0.3 seconds later")
    }

    func testReducedMotionDrawsTheSameRing() throws {
        let still = try stage(ring("nil"))
        still.painter.reducesMotion = true
        XCTAssertEqual(try still.shot(0, 0.6), try stage(ring("nil")).shot(0, 0.6))
    }

    func testARingRunsOnTheClockOfItsView() throws {
        XCTAssertEqual(try stage(ring("nil") + ".speed(0.5)").shot(0, 1.2), try stage(ring("nil")).shot(0, 0.6))
        let source = "ZStack { \(ring("nil", width: 50, height: 50)).beginTime(1) }.replicate(count: 2, x: 50, delay: 0.5)"
        let copies = try stage(source).shot(0, 2.4)
        check(try arc(copies, center: CGPoint(x: 25, y: 25), radius: 21), 263, 286.2, "the first", within: 5)
        check(try arc(copies, center: CGPoint(x: 75, y: 25), radius: 21), 69, 194.9, "the second, half a second later", within: 5)
        let paused = try stage(source)
        paused.painter.animations.pausedLoops = { { _ in true } }
        let held = try stage(source).shot(0, 1.708)
        for time in [0, 0.5, 2] { XCTAssertEqual(try paused.shot(time), held) }
        paused.painter.animations.pausedLoops = { nil }
        XCTAssertEqual(held, try paused.shot(2))
    }

    func testAWideRingIsAsWideAsItsFrameAndCutByIt() throws {
        let picture = try XCTUnwrap(TestPNG.decode(try stage(ring("1", height: 40)).shot(0, 1)))
        for x in [3.0, 96] { XCTAssertTrue(isRed(picture, x, 20), "\(x)") }
        for y in [0.0, 39, 41, 64] { XCTAssertFalse(isRed(picture, 50, y), "\(y)") }
        XCTAssertFalse(isRed(picture, 12, 44))
    }
}
