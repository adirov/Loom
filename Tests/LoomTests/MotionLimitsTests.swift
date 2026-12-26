import LoomCore
import LoomCoreAnimation
import XCTest

final class MotionLimitsTests: XCTestCase {
    private func frames(duration: Double = 60, repeats: Float = 1000, delay: Double = 30, settle: Double = 40) -> LoomKeyframes {
        var made = LoomKeyframes(values: ["opacity": [1, 0]], duration: duration, repeatCount: repeats, autoreverse: false, delay: delay, timing: .named("linear"))
        made.settle = settle
        return made
    }

    func testTheTrustDecidesTheLimits() {
        XCTAssertEqual(LoomMotionLimits.of(.untrusted), LoomMotionLimits(duration: 10, repeats: 100))
        XCTAssertEqual(LoomMotionLimits.of(.user), LoomMotionLimits(duration: 600, repeats: .infinity))
        XCTAssertEqual(LoomMotionLimits.of(.app), LoomMotionLimits.trusted)
        XCTAssertEqual(LoomLimits.of(.untrusted), LoomLimits.untrusted)
        XCTAssertEqual(LoomLimits.of(.user), LoomLimits.trusted)
        XCTAssertEqual(LoomLimits.of(.app), LoomLimits.trusted)
        XCTAssertEqual([LoomMotionLimits.untrusted.blurLimit, LoomMotionLimits.trusted.blurLimit], [30, 200])
    }

    func testAnUntrustedTimelineStopsAtTenSecondsAndAHundredRepeats() {
        let limited = LoomMotionLimits.untrusted.limited(frames())
        XCTAssertEqual(limited.duration, 10)
        XCTAssertEqual(limited.repeatCount, 100)
        XCTAssertEqual(limited.delay, 10)
        XCTAssertEqual(limited.settle, 10)
        XCTAssertEqual(limited.values, frames().values, "only the times are cut")
    }

    func testATimelineWithinTheLimitsIsNotChanged() {
        let own = frames(duration: 2, repeats: 3, delay: 0.5, settle: 0.25)
        XCTAssertEqual(LoomMotionLimits.untrusted.limited(own), own)
        XCTAssertEqual(LoomMotionLimits.trusted.limited(frames(duration: 500, repeats: .infinity, delay: 100, settle: 5)).repeatCount, .infinity)
        XCTAssertEqual(LoomMotionLimits.trusted.limited(frames(duration: 1000)).duration, 600)
    }

    func testPlainSecondsAndTheStartOfAViewClock() {
        XCTAssertEqual(LoomMotionLimits.untrusted.seconds(1000), 10)
        XCTAssertEqual(LoomMotionLimits.untrusted.seconds(0.25), 0.25)
        XCTAssertEqual(LoomMotionLimits.untrusted.begin(1e9), 10, "beginTime 1e9 must not freeze a view for ever")
        XCTAssertEqual(LoomMotionLimits.untrusted.begin(-3), 0)
        XCTAssertEqual(LoomMotionLimits.trusted.begin(30), 30)
    }

    func testASpringThatWouldPlayLongerThanTheLimitIsCutAtIt() {
        let long = LoomCurve.spring(response: 1, bounce: 0.95)
        XCTAssertGreaterThan(long.playingDuration, 10, "a response of one second settles in about twenty")
        let cut = LoomMotionLimits.untrusted.limited(long)
        XCTAssertEqual(cut.playingDuration, 10)
        XCTAssertEqual(cut.duration, 10)
        XCTAssertGreaterThan(cut.progress(at: 5), 0)
        var played = long
        played.duration = long.playingDuration
        XCTAssertLessThan(abs(cut.progress(at: 5) - played.progress(at: 5)), 1e-9, "until then it is the same spring")
        XCTAssertEqual(cut.progress(at: 10), 1)
        XCTAssertEqual(LoomMotionLimits.trusted.limited(LoomCurve.spring(response: 3600, bounce: 0)).playingDuration, 600)
        XCTAssertEqual(LoomMotionLimits.trusted.limited(long), long, "trusted documents may play it")
    }

    func testCurvesThatEndInTimeAreNotChanged() {
        let spring = LoomCurve.spring(response: 0.5, bounce: 0)
        XCTAssertEqual(LoomMotionLimits.untrusted.limited(spring), spring)
        let timing = LoomCurve(kind: .timing("easeOut"), duration: 0.3, delay: 0)
        XCTAssertEqual(LoomMotionLimits.untrusted.limited(timing), timing)
    }
}
