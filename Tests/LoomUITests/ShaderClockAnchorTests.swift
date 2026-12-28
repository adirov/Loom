import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class ShaderClockAnchorTests: XCTestCase {
    private static let smoothstep: Value = .list([.double(1.0 / 3), .int(0), .double(2.0 / 3), .int(1)])

    private func introTime(from: Double, finishStart: Double, now: Double) -> Double {
        let p = min(1, max(0, (now - finishStart) / 0.15))
        return from + (2.1 - from) * (p * p * (3 - 2 * p))
    }

    func testSinceMakesTheClockTheSecondsSinceAMediaTime() throws {
        let anchor = try XCTUnwrap(LoomShaderClock(.record(["since": .double(100)]))?.anchor)
        XCTAssertEqual(anchor.time(at: 100.5), 0.5, accuracy: 1e-9)
        XCTAssertEqual(anchor.time(at: 99), 0, "before since the clock holds at from")
        let offset = try XCTUnwrap(LoomShaderClock(.record(["since": .double(100), "from": .double(0.3)]))?.anchor)
        XCTAssertEqual(offset.time(at: 100.5), 0.8, accuracy: 1e-9)
        XCTAssertNil(LoomShaderClock(.record(["since": .int(-1)]))?.anchor, "a non-positive since leaves the plain clock, like keyframes(since:)")
        XCTAssertNil(LoomShaderClock(.record(["speed": .double(0.5)]))?.anchor)
    }

    func testWarpFollowsTheSendOpeningFastForward() throws {
        let from = 0.62, start = 200.0
        let anchor = try XCTUnwrap(LoomShaderClock(.record(["since": .double(start), "from": .double(from), "to": .double(2.1), "duration": .double(0.15), "curve": Self.smoothstep]))?.anchor)
        for i in 0...30 {
            let now = start + 0.15 * Double(i) / 30
            XCTAssertEqual(anchor.time(at: now), introTime(from: from, finishStart: start, now: now), accuracy: 1e-4, "frame \(i)")
        }
        XCTAssertEqual(anchor.time(at: start + 0.25), 2.2, accuracy: 1e-9, "after the warp the clock runs on in real time from to")
        let named = try XCTUnwrap(LoomShaderClock(.record(["since": .double(start), "to": .double(1), "duration": .double(1), "curve": .string("cubicBezier(0.333333, 0, 0.666667, 1)")]))?.anchor)
        XCTAssertEqual(named.time(at: start + 0.25), 0.15625, accuracy: 1e-4)
    }

    func testCompilerAcceptsTheAnchorFields() throws {
        _ = try LoomCompiler.compile("""
        state since = 0.0
        state from = 0.0
        Rect().fill("#FF0000").frame(width: 8, height: 4)
            .layerEffect("mosaic", [2, 1], 0.08, animated: true, clock: ["since": since, "from": from, "to": 2.1, "duration": 0.15, "curve": [0.333333, 0, 0.666667, 1]])
        """, trust: .app)
        XCTAssertThrowsError(try LoomCompiler.compile("""
        Rect().layerEffect("mosaic", [2, 1], animated: true, clock: ["start": 1])
        """, trust: .app))
    }

    #if DEBUG || LOOM_TEST_CLOCK
    @MainActor func testMosaicTimeFollowsAFinishAnchoredInState() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let document = try LoomCompiler.compile("""
        state since = 0.0
        state from = 0.0
        state finishing = false
        Rect().fill("#FF0000").frame(width: 8, height: 4)
            .layerEffect("mosaic", [2, 1], 0.08, animated: true, clock: finishing ? ["since": since, "from": from, "to": 2.1, "duration": 0.15, "curve": [0.333333, 0, 0.666667, 1]] : ["since": since])
            .id("target")
        """, trust: .app)
        let view = LoomView(document: document, frame: CGRect(x: 0, y: 0, width: 8, height: 4), trust: .app, rendersInitially: false)
        let clock = try XCTUnwrap(LoomTestAnimationClock(view: view, framesPerSecond: 60))
        let openingStart = 1.0
        view.runtime.set("since", .double(openingStart))
        clock.advance()
        let shader = try XCTUnwrap(view.mountedLayer("target")?.shader)
        for _ in 0..<30 { clock.advance() }
        XCTAssertEqual(shader.shaderTime, clock.time, accuracy: 1e-6, "the opening runs on the media time since its start")
        let finishStart = 1 + clock.time
        let from = finishStart - openingStart
        view.runtime.set("since", .double(finishStart))
        view.runtime.set("from", .double(from))
        view.runtime.set("finishing", .bool(true))
        for frame in 0..<9 {
            clock.advance()
            XCTAssertEqual(shader.shaderTime, introTime(from: from, finishStart: finishStart, now: 1 + clock.time), accuracy: 1e-4, "finish frame \(frame)")
        }
        XCTAssertEqual(shader.shaderTime, 2.1, accuracy: 1e-6, "the finish lands on the end of the intro")
    }
    #endif
}
