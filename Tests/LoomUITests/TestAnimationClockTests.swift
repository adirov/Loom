#if DEBUG || LOOM_TEST_CLOCK
import AppKit
import XCTest
@testable import LoomCompiler
@_spi(LoomBench) @testable import LoomUI

final class TestAnimationClockTests: XCTestCase {
    @MainActor func testSubscribersUseExactFrameIntervalsAndStayLocalToTheView() throws {
        let document = try LoomCompiler.compile("Rect().frame(width: 40, height: 40)")
        let a = LoomView(document: document, trust: .app, rendersInitially: false)
        let b = LoomView(document: document, rendersInitially: false)
        XCTAssertNil(LoomTestAnimationClock(view: a, framesPerSecond: 0))
        let first = try XCTUnwrap(LoomTestAnimationClock(view: a, framesPerSecond: 120))
        let second = try XCTUnwrap(LoomTestAnimationClock(view: b, framesPerSecond: 60))
        var intervals: [Double] = []
        let cancel = a.loomFrames(maxFps: 60) { intervals.append($0) }
        for _ in 0..<120 { first.advance() }
        XCTAssertEqual(first.time, 1)
        XCTAssertEqual(second.frame, 0)
        XCTAssertEqual(intervals.count, 60)
        XCTAssertTrue(intervals.allSatisfy { abs($0 - 1.0 / 60) < 1e-12 })
        XCTAssertFalse(a.frameClockRunning)
        cancel()
        first.advance()
        XCTAssertEqual(intervals.count, 60)
    }

    @MainActor func testKeyframesAndSpringRenderReproducibleFrames() throws {
        guard #available(macOS 10.15, *) else { throw XCTSkip("Metal readback requires macOS 10.15") }
        let document = try LoomCompiler.compile("""
        state moved = false
        ZStack {
            Circle().frame(width: 12, height: 12).fill("red").offset(x: moved ? 12 : -12).animation(.spring(response: 0.4, bounce: 0.2)).id("dot")
            Rect().frame(width: 8, height: 8).fill("blue").keyframes(opacity: [0, 1, 0], duration: 1)
        }.frame(width: 48, height: 32)
        """)
        func sequence() throws -> [[UInt8]] {
            let size = CGSize(width: 48, height: 32)
            let view = LoomView(document: document, frame: CGRect(origin: .zero, size: size), rendersInitially: false)
            let probe = try SurfacePixelProbe(size: size, scale: 1)
            let root = try XCTUnwrap(view.layer)
            probe.root.addSublayer(root)
            let clock = try XCTUnwrap(LoomTestAnimationClock(view: view, framesPerSecond: 60))
            var frames = [try probe.pixels()]
            view.runtime.set("moved", .bool(true))
            view.updateNow()
            for index in 1...60 {
                clock.advance()
                if [6, 18, 30, 60].contains(index) { frames.append(try probe.pixels()) }
            }
            return frames
        }
        let reference = try sequence()
        XCTAssertGreaterThan(Set(reference).count, 3)
        XCTAssertTrue(try sequence() == reference)
    }

    @MainActor func testDelayedRepeatingKeyframesStartOnTheViewClock() throws {
        guard #available(macOS 10.15, *) else { throw XCTSkip("Metal readback requires macOS 10.15") }
        let document = try LoomCompiler.compile("""
        Rect().frame(width: 8, height: 8).fill("black").keyframes(opacity: [1, 0, 1], duration: 1, delay: 0.5, repeat: true, curve: "linear")
        """)
        let size = CGSize(width: 8, height: 8)
        let view = LoomView(document: document, frame: CGRect(origin: .zero, size: size), trust: .app, rendersInitially: false)
        let probe = try SurfacePixelProbe(size: size, scale: 1)
        probe.root.addSublayer(try XCTUnwrap(view.layer))
        let clock = try XCTUnwrap(LoomTestAnimationClock(view: view, framesPerSecond: 60))
        func opacity() throws -> Double {
            let pixels = try probe.pixels()
            return 1 - Double(pixels[(4 * 8 + 4) * 4]) / 255
        }
        for _ in 0..<12 { clock.advance() }
        XCTAssertEqual(try opacity(), 1, accuracy: 0.02)
        for _ in 0..<48 { clock.advance() }
        XCTAssertEqual(try opacity(), 0, accuracy: 0.02)
        for _ in 0..<15 { clock.advance() }
        XCTAssertEqual(try opacity(), 0.5, accuracy: 0.03)
        for _ in 0..<60 { clock.advance() }
        XCTAssertEqual(try opacity(), 0.5, accuracy: 0.03)
    }

    @MainActor func testShaderPhaseStartsWhenCreated() throws {
        let view = LoomView(document: try LoomCompiler.compile("Rect()"), rendersInitially: false)
        let clock = try XCTUnwrap(LoomTestAnimationClock(view: view, framesPerSecond: 60))
        for _ in 0..<30 { clock.advance() }
        let owner = LoomLayer()
        let shader = LoomShaderState(owner: owner)
        shader.useManualTime(try XCTUnwrap(view.frameClock))
        shader.animated = true
        XCTAssertEqual(shader.time, 0)
        for _ in 0..<15 { clock.advance() }
        XCTAssertEqual(shader.time, 0.25, accuracy: 1e-12)
        shader.animated = false
        XCTAssertEqual(shader.time, 0)
    }
}
#endif
