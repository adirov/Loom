import XCTest
import Foundation
import LoomSIMD
@testable import LoomGame

final class CoreTests: XCTestCase {
    func testPixelArtParserPreservesWhitespaceAndUnicodeGraphemes() throws {
        let palette: [(key: Character, rgba: UInt32)] = [("a", 0x112233FF), ("b", 0x667788FF), ("K", 0xCCDD00FF)]
        let ascii = try LoomPixelArt.parse("a\tb \r\n.\u{000B}a", width: 2, height: 2, palette: palette)
        XCTAssertEqual(ascii.indices, [1, 2, 0, 1])
        XCTAssertEqual(ascii.palette, [0, 0x112233FF, 0x667788FF, 0xCCDD00FF])

        let unicode = try LoomPixelArt.parse("K\u{2003}a", width: 2, height: 1, palette: palette)
        XCTAssertEqual(unicode.indices, [3, 1])
        let combined = try LoomPixelArt.parse("e\u{301}", width: 1, height: 1, palette: [("é", 0xABCDEF80)])
        XCTAssertEqual(combined.indices, [1])

        XCTAssertThrowsError(try LoomPixelArt.parse("a?\u{301}", width: 2, height: 1, palette: palette)) {
            XCTAssertEqual($0 as? LoomPixelArtError, LoomPixelArtError("pixels data uses \"?\u{301}\", which is not in the palette"))
        }
    }

    func testPixelArtMixedRunsAndSinglePixels() {
        XCTAssertEqual(LoomPixelArt.decode("A1B2CBA", width: 3, height: 2, colors: 3), [0, 1, 2, 2, 1, 0])
        XCTAssertNil(LoomPixelArt.decode("A1B2CBD", width: 3, height: 2, colors: 3))
        XCTAssertNil(LoomPixelArt.decode("A1B2CBAA", width: 3, height: 2, colors: 3))
        XCTAssertNil(LoomPixelArt.decode("0A", width: 1, height: 1, colors: 2))
        XCTAssertNil(LoomPixelArt.decode("00A", width: 1, height: 1, colors: 2))
        XCTAssertNil(LoomPixelArt.decode("A0", width: 1, height: 1, colors: 2))
        XCTAssertNil(LoomPixelArt.decode("2A00", width: 2, height: 1, colors: 2))
    }

    func testPixelArtPremultipliesPaletteChannelsIndependently() {
        let art = LoomPixelArt(width: 4, height: 2,
                               palette: [0xFFFFFFFF, 0xFE010580, 0xFA8040FF, 0xABCDEF00],
                               indices: [1, 0, 2, 1, 3, 5, 2, 0])
        XCTAssertEqual(art.premultipliedRGBA(), [
            127, 0, 2, 128, 0, 0, 0, 0, 250, 128, 64, 255, 127, 0, 2, 128,
            0, 0, 0, 0, 0, 0, 0, 0, 250, 128, 64, 255, 0, 0, 0, 0,
        ])
    }

    func run(_ clock: inout LoomFixedClock, frameHz: Double, seconds: Double) -> [Int] {
        var out: [Int] = []
        for _ in 0..<Int((seconds * frameHz).rounded()) { out.append(clock.advance(1 / frameHz)) }
        return out
    }

    func testFixedClockStepsTheSameAt60And120Hz() {
        var a = LoomFixedClock(hz: 120), b = LoomFixedClock(hz: 120)
        let sixty = run(&a, frameHz: 60, seconds: 3)
        let oneTwenty = run(&b, frameHz: 120, seconds: 3)
        XCTAssertEqual(a.steps, 360)
        XCTAssertEqual(b.steps, 360)
        XCTAssertTrue(sixty.allSatisfy { $0 == 2 })
        XCTAssertTrue(oneTwenty.allSatisfy { $0 == 1 })
        XCTAssertEqual(a.alpha, 0)
        for hz in [30.0, 75, 90, 144, 165, 240] {
            var c = LoomFixedClock(hz: 120, maxSteps: 8)
            _ = run(&c, frameHz: hz, seconds: 10)
            XCTAssertEqual(c.steps, 1200, "\(hz) Hz")
        }
    }

    func testFixedClockPauseTimeScaleAndDroppedSteps() {
        var c = LoomFixedClock(hz: 60)
        c.paused = true
        XCTAssertEqual(c.advance(1), 0)
        c.paused = false
        c.setTimeScale(0.25)
        _ = run(&c, frameHz: 60, seconds: 4)
        XCTAssertEqual(c.steps, 60)
        c.setTimeScale(.nan)
        XCTAssertEqual(c.timeScale, 1)
        c.setTimeScale(100)
        XCTAssertEqual(c.timeScale, LoomFixedClock.maxTimeScale)
        c.setTimeScale(1)
        let before = c.steps
        XCTAssertEqual(c.advance(10), 4)
        XCTAssertEqual(c.steps - before, 4)
        XCTAssertGreaterThan(c.dropped, 0)
        XCTAssertEqual(LoomFixedClock.ticksEvery(hz: 120, tickHz: 60), 2)
        XCTAssertEqual(LoomFixedClock.ticksEvery(hz: 120, tickHz: 15), 8)
        XCTAssertEqual(LoomFixedClock.ticksEvery(hz: 120, tickHz: 50), 3)
    }

    func testFixedClockInterpolationAlpha() {
        var c = LoomFixedClock(hz: 60)
        XCTAssertEqual(c.advance(1 / 120), 0)
        XCTAssertEqual(c.alpha, 0.5, accuracy: 1e-6)
        XCTAssertEqual(c.advance(1 / 120), 1)
        XCTAssertEqual(c.alpha, 0, accuracy: 1e-6)
    }

    func testFixedClockResetClearsTimeFromEarlierStepRates() {
        var clock = LoomFixedClock(hz: 120)
        XCTAssertEqual(clock.advance(1 / 60), 2)
        clock.setHz(60)
        XCTAssertEqual(clock.advance(1 / 60), 1)
        XCTAssertEqual(clock.time, 1 / 30, accuracy: 1e-12)

        clock.reset()
        XCTAssertEqual(clock.time, 0)
        XCTAssertEqual(clock.steps, 0)
        XCTAssertEqual(clock.advance(1 / 60), 1)
        XCTAssertEqual(clock.time, 1 / 60, accuracy: 1e-12)
    }

    func testCameraSettlesAtDistantWorldCoordinates() {
        var rig = LoomCameraRig()
        rig.reset(to: SIMD3(9800, 0, 0))
        let target = SIMD3<Float>(10000, 0, 0)
        rig.step(target: target, velocity: .zero, dt: 1 / 120)
        XCTAssertLessThan(rig.position.x, target.x)
        XCTAssertFalse(rig.settled)
        for _ in 0..<600 { rig.step(target: target, velocity: .zero, dt: 1 / 120) }
        XCTAssertEqual(rig.position, target)
        XCTAssertTrue(rig.settled)
    }

    func testCameraIsNotSettledWhileTheLastShakeIsStillDrawn() {
        var rig = LoomCameraRig()
        rig.smoothing = 0
        rig.seed(7)
        rig.reset(to: .zero)
        rig.shake(1)
        while rig.trauma > 0 { rig.step(target: .zero, velocity: .zero, dt: 1 / 60) }
        XCTAssertNotEqual(rig.interpolated(0.5), .zero)
        XCTAssertFalse(rig.settled)
        rig.step(target: .zero, velocity: .zero, dt: 1 / 60)
        XCTAssertEqual(rig.interpolated(0.5), .zero)
        XCTAssertTrue(rig.settled)
    }

    func testCameraResetClearsActiveShakeTrauma() {
        var rig = LoomCameraRig()
        rig.smoothing = 0
        rig.seed(7)
        rig.reset(to: .zero)
        rig.shake(0.9)
        rig.step(target: .zero, velocity: .zero, dt: 1 / 60)
        XCTAssertGreaterThan(rig.trauma, 0)

        let spawn = SIMD3<Float>(100, 50, 0)
        rig.reset(to: spawn)
        XCTAssertEqual(rig.trauma, 0)
        XCTAssertEqual(rig.shakeOffset, .zero)
        XCTAssertTrue(rig.settled)

        rig.step(target: spawn, velocity: .zero, dt: 1 / 60)
        XCTAssertEqual(rig.shakeOffset, .zero)
        XCTAssertEqual(rig.interpolated(0.5), spawn)
    }

    func testCameraDeadZoneBoundsLookAheadAndShake() {
        var cam = LoomCameraRig()
        cam.smoothing = 0
        cam.deadZone = SIMD3(100, 60, 0)
        cam.reset(to: SIMD3(200, 100, 0))
        cam.step(target: SIMD3(240, 120, 0), velocity: .zero, dt: 1 / 60)
        XCTAssertEqual(cam.position, SIMD3(200, 100, 0))
        cam.step(target: SIMD3(300, 100, 0), velocity: .zero, dt: 1 / 60)
        XCTAssertEqual(cam.position.x, 250, accuracy: 1e-4)
        cam.boundsMin = SIMD3(0, 0, 0)
        cam.boundsMax = SIMD3(1000, 300, 0)
        cam.viewHalf = SIMD3(200, 150, 0)
        cam.step(target: SIMD3(2000, -500, 0), velocity: .zero, dt: 1 / 60)
        XCTAssertEqual(cam.position.x, 800, accuracy: 1e-4)
        XCTAssertEqual(cam.position.y, 150, accuracy: 1e-4)
        cam.viewHalf = SIMD3(800, 150, 0)
        cam.step(target: SIMD3(0, 0, 0), velocity: .zero, dt: 1 / 60)
        XCTAssertEqual(cam.position.x, 500, accuracy: 1e-4)

        var look = LoomCameraRig()
        look.smoothing = 0
        look.lookAhead = SIMD3(0.5, 0, 0)
        look.lookAheadSmoothing = 0
        look.reset(to: .zero)
        look.step(target: .zero, velocity: SIMD3(100, 0, 0), dt: 1 / 60)
        XCTAssertEqual(look.position.x, 50, accuracy: 1e-4)

        var smooth = LoomCameraRig()
        smooth.smoothing = 0.2
        smooth.reset(to: .zero)
        for _ in 0..<12 { smooth.step(target: SIMD3(100, 0, 0), velocity: .zero, dt: 1 / 60) }
        var twice = LoomCameraRig()
        twice.smoothing = 0.2
        twice.reset(to: .zero)
        for _ in 0..<24 { twice.step(target: SIMD3(100, 0, 0), velocity: .zero, dt: 1 / 120) }
        XCTAssertEqual(smooth.position.x, twice.position.x, accuracy: 1e-3)
        XCTAssertEqual(smooth.position.x, 100 * (1 - exp(-1)), accuracy: 0.01)

        var shaky = LoomCameraRig()
        shaky.smoothing = 0
        shaky.seed(7)
        shaky.reset(to: .zero)
        shaky.shake(1)
        var peak: Float = 0
        for _ in 0..<120 {
            shaky.step(target: .zero, velocity: .zero, dt: 1 / 60)
            peak = max(peak, simd_length(shaky.shakeOffset))
            XCTAssertLessThanOrEqual(abs(shaky.shakeOffset.x), 8.001)
        }
        XCTAssertGreaterThan(peak, 2)
        XCTAssertEqual(shaky.trauma, 0)
        XCTAssertEqual(shaky.shakeOffset, .zero)
        shaky.step(target: .zero, velocity: .zero, dt: 1 / 60)
        XCTAssertTrue(shaky.settled)
        let mid = shaky.interpolated(0.5)
        XCTAssertEqual(mid, .zero)
    }

    func testPixelColorRefusesASignInPlaceOfAHexDigit() {
        XCTAssertNil(LoomPixelArt.color("#+fffff"))
        XCTAssertNil(LoomPixelArt.color("+fffffff"))
        XCTAssertEqual(LoomPixelArt.color("#fff"), 0xFFFF_FFFF)
    }

    func sheet() -> LoomSpriteSheet {
        LoomSpriteSheet(image: "hero", frameWidth: 16, frameHeight: 16, columns: 4, margin: 1, spacing: 2, clips: [
            LoomSpriteClip(name: "idle", frames: [0, 1], fps: 2),
            LoomSpriteClip(name: "run", frames: [4, 5, 6, 7], fps: 10, events: [LoomSpriteEvent(frame: 1, name: "step"), LoomSpriteEvent(frame: 3, name: "step")]),
            LoomSpriteClip(name: "land", frames: [8, 9], fps: 10, loop: false, next: "idle"),
            LoomSpriteClip(name: "die", frames: [10, 11], fps: 10, loop: false),
        ])
    }

    func testSpriteAdvanceAcrossMultipleLoopsAtExactBoundary() {
        let s = sheet()
        var run = LoomSpriteAnimator(clip: 1)
        var events: [String] = []
        run.advance(1.4, sheet: s, event: { _, name in events.append(name) }, ended: { _ in })
        XCTAssertEqual(run.frame(in: s), 6)
        XCTAssertEqual(run.time, 0)
        XCTAssertEqual(events, Array(repeating: "step", count: 7))
        var land = LoomSpriteAnimator(clip: 2)
        land.advance(0.75, sheet: s, event: { _, _ in }, ended: { _ in })
        XCTAssertEqual(land.clip, 0)
        XCTAssertEqual(land.index, 1)
        XCTAssertEqual(land.time, 0.05, accuracy: 1e-12)
    }

    func testSpriteAdvanceMatchesSeekAtFrameBoundary() {
        let s = sheet()
        var reference = LoomSpriteAnimator(clip: 1)
        reference.seek(0.3, sheet: s)
        var run = LoomSpriteAnimator(clip: 1)
        var events: [String] = []
        run.advance(0.3, sheet: s, event: { _, name in events.append(name) }, ended: { _ in })
        XCTAssertEqual(run.frame(in: s), reference.frame(in: s))
        XCTAssertEqual(events, ["step", "step"])
        run.advance(0.09999, sheet: s, event: { _, _ in }, ended: { _ in })
        XCTAssertEqual(run.frame(in: s), 7)
    }

    func testSpriteSeekKeepsTheCurrentFrameForItsFullDuration() {
        let s = sheet()
        var run = LoomSpriteAnimator(clip: 1)
        run.seek(0.3, sheet: s)
        XCTAssertEqual(run.frame(in: s), 7)
        run.advance(0.05, sheet: s, event: { _, _ in }, ended: { _ in })
        XCTAssertEqual(run.frame(in: s), 7)
        var land = LoomSpriteAnimator(clip: 2)
        land.seek(0.15, sheet: s)
        XCTAssertFalse(land.finished)
        var ended: [Int] = []
        land.advance(0.06, sheet: s, event: { _, _ in }, ended: { ended.append($0) })
        XCTAssertEqual(ended, [2])
        XCTAssertEqual(land.clip, 0)
        var die = LoomSpriteAnimator(clip: 3)
        die.seek(0.2, sheet: s)
        XCTAssertTrue(die.finished)
        XCTAssertEqual(die.frame(in: s), 11)
    }

    func testSpriteClipsEventsAndStateSwitching() {
        let s = sheet()
        XCTAssertEqual(s.sourceRect(frame: 5).x, 1 + 18)
        XCTAssertEqual(s.sourceRect(frame: 5).y, 1 + 18)
        var a = LoomSpriteAnimator()
        var events: [String] = []
        var ends: [Int] = []
        a.play(1)
        XCTAssertEqual(a.frame(in: s), 4)
        for _ in 0..<40 { a.advance(1 / 120, sheet: s, event: { _, n in events.append(n) }, ended: { ends.append($0) }) }
        XCTAssertEqual(a.frame(in: s), 7)
        XCTAssertEqual(events, ["step", "step"])
        a.advance(0.1, sheet: s, event: { _, n in events.append(n) }, ended: { ends.append($0) })
        XCTAssertEqual(a.frame(in: s), 4)
        a.play(2)
        a.advance(0.25, sheet: s, event: { _, _ in }, ended: { ends.append($0) })
        XCTAssertEqual(ends, [2])
        XCTAssertEqual(a.clip, 0)
        a.play(3)
        a.advance(1, sheet: s, event: { _, _ in }, ended: { ends.append($0) })
        XCTAssertTrue(a.finished)
        XCTAssertEqual(a.frame(in: s), 11)
        XCTAssertFalse(a.advance(1, sheet: s, event: { _, _ in }, ended: { _ in }))
        a.play(3)
        XCTAssertTrue(a.finished)
        a.play(3, restart: true)
        XCTAssertFalse(a.finished)
        var b = LoomSpriteAnimator(clip: 1)
        b.speed = 2
        b.advance(0.1, sheet: s, event: { _, _ in }, ended: { _ in })
        XCTAssertEqual(b.frame(in: s), 6)
        b.seek(0.35, sheet: s)
        XCTAssertEqual(b.frame(in: s), 7)
        var at60 = LoomSpriteAnimator(clip: 1), at120 = LoomSpriteAnimator(clip: 1)
        for _ in 0..<61 { at60.advance(1 / 60, sheet: s, event: { _, _ in }, ended: { _ in }) }
        for _ in 0..<122 { at120.advance(1 / 120, sheet: s, event: { _, _ in }, ended: { _ in }) }
        XCTAssertEqual(at60.frame(in: s), at120.frame(in: s))
    }
}
