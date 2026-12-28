import LoomCore
import XCTest

final class InfiniteProgressMotionTests: XCTestCase {
    private typealias Style = InfiniteProgressMotion.Style

    private func style(_ progress: Double?, lineWidth: CGFloat? = nil, inset: CGFloat = 0) -> Style { Style(progress: progress, lineWidth: lineWidth, inset: inset) }

    private func sweep(from: Double, to: Double, at time: Double = 0) -> InfiniteProgressMotion.Sweep? {
        var motion = InfiniteProgressMotion()
        _ = motion.apply(style(from))
        _ = motion.sweep(at: time, moving: false)
        _ = motion.apply(style(to))
        return motion.sweep(at: time, moving: false)
    }

    func testTheRingFillsTheSizeItIsGiven() {
        let size = CGSize(width: 50, height: 40)
        let plain = InfiniteProgressRing(size: size, style: style(nil))
        XCTAssertEqual(plain.center, CGPoint(x: 25, y: 20))
        XCTAssertEqual(plain.lineWidth, 2.25)
        XCTAssertEqual(plain.radius, 21.375)
        let thick = InfiniteProgressRing(size: size, style: style(nil, lineWidth: 4, inset: 6))
        XCTAssertEqual(thick.lineWidth, 4)
        XCTAssertEqual(thick.radius, 20)
        let tiny = InfiniteProgressRing(size: CGSize(width: 4, height: 4), style: style(nil))
        XCTAssertEqual(tiny.lineWidth, 1.6)
        XCTAssertEqual(tiny.radius, 0)
        XCTAssertEqual(InfiniteProgressRing(size: .zero, style: style(0.5, lineWidth: 2)).radius, 0)
    }

    func testOnlyAChangedStyleRestartsTheMotion() {
        var motion = InfiniteProgressMotion()
        XCTAssertEqual(motion.apply(style(nil)), .started)
        XCTAssertTrue(motion.isStarted)
        XCTAssertEqual(motion.apply(style(nil)), .none)
        XCTAssertEqual(motion.apply(style(0)), .updated)
        XCTAssertEqual(motion.apply(style(0, inset: 2)), .updated)
        XCTAssertEqual(motion.apply(style(0, lineWidth: 2, inset: 2)), .updated)
        XCTAssertEqual(motion.apply(style(-3, lineWidth: 2, inset: 2)), .none)
        XCTAssertEqual(motion.apply(style(7, lineWidth: 2, inset: 2)), .updated)
        XCTAssertEqual(motion.style.progress, 1)
    }

    func testALongSweepTakesLonger() throws {
        func duration(_ from: Double, _ to: Double) throws -> Double {
            try XCTUnwrap(sweep(from: from, to: to)).duration
        }
        XCTAssertEqual(try duration(0, 0.25), 0.2)
        XCTAssertEqual(try duration(0, 0.35), 0.425, accuracy: 1e-9)
        XCTAssertEqual(try duration(0, 0.5), 0.65, accuracy: 1e-9)
        XCTAssertEqual(try duration(0, 1), 0.65, accuracy: 1e-9)
        XCTAssertEqual(try duration(1, 0), 0.2)
    }

    func testASweepEasesBetweenItsEnds() throws {
        let sweep = try XCTUnwrap(sweep(from: 0.2, to: 0.6, at: 10))
        XCTAssertEqual(sweep.value(at: 9), 0.2)
        XCTAssertEqual(sweep.value(at: 10), 0.2)
        XCTAssertEqual(sweep.value(at: 10 + sweep.duration / 2), 0.4, accuracy: 1e-6)
        XCTAssertEqual(sweep.value(at: 10 + sweep.duration / 4), 0.2 + 0.4 * 0.12916, accuracy: 1e-4)
        XCTAssertEqual(sweep.value(at: 10 + sweep.duration), 0.6, accuracy: 1e-9)
        XCTAssertEqual(sweep.value(at: 99), 0.6, accuracy: 1e-9)
    }

    func testASweepStartsFromWhatTheRingShows() throws {
        var motion = InfiniteProgressMotion()
        _ = motion.apply(style(0.8))
        let first = try XCTUnwrap(motion.sweep(at: 0, moving: false))
        XCTAssertEqual(first.from, 0)
        _ = motion.apply(style(0.1))
        let second = try XCTUnwrap(motion.sweep(at: 0.2, moving: true))
        XCTAssertEqual(second.from, first.value(at: 0.2))
        XCTAssertGreaterThan(second.from, 0.1)
        XCTAssertLessThan(second.from, 0.8)
        _ = motion.apply(style(nil))
        XCTAssertNil(motion.sweep(at: 0.3, moving: true))
        _ = motion.apply(style(0.5))
        XCTAssertEqual(motion.sweep(at: 0.4, moving: false)?.from, 0)
    }

    private func motion(_ progress: Double?, at time: Double = 0, moving: Bool = true) -> InfiniteProgressMotion {
        var motion = InfiniteProgressMotion()
        show(style(progress), in: &motion, at: time, moving: moving)
        return motion
    }

    private func show(_ style: Style, in motion: inout InfiniteProgressMotion, at time: Double, moving: Bool = true) {
        if motion.apply(style) != .none { _ = motion.sweep(at: time, moving: moving) }
    }

    private func degrees(_ motion: InfiniteProgressMotion, at time: Double) -> (from: Double, length: Double) {
        let arc = motion.arc(at: time), from = Double(arc.turn) * 180 / .pi + Double(arc.start) * 360
        return (from.truncatingRemainder(dividingBy: 360), Double(arc.end - arc.start) * 360)
    }

    func testTheArcIsWhereCoreAnimationDrawsIt() {
        let endless = [(0.1, 237.2, 2.3), (0.3, 285.3, 21.0), (0.6, 357.5, 85.1), (0.708, 23.2, 120), (0.9, 69.0, 194.9), (1.2, 141.2, 334.8), (1.3, 190.4, 334.8), (1.5, 334.6, 238.6),
                       (1.8, 167.9, 117.4), (2.2, 0.3, 20.9), (2.4, 66.7, 2.3), (2.6, 117.2, 2.4), (3, 213.2, 58.4), (4.1, 282.4, 194.9), (5.9, 189.2, 194.9)]
        let part = [(0.05, 225.4, 2.6), (0.1, 237.3, 10.4), (0.2, 261.2, 41.6), (0.3, 285.3, 86.2), (0.4, 309.2, 124.7), (0.5, 333.2, 142.5), (0.65, 9.3, 143.8), (1, 93.2, 143.8), (2, 333.2, 143.8)]
        for (progress, moments) in [(nil, endless), (0.4, part)] as [(Double?, [(Double, Double, Double)])] {
            let motion = motion(progress, at: 7)
            for (time, from, length) in moments {
                let arc = degrees(motion, at: 7 + time)
                XCTAssertEqual(arc.from, from, accuracy: 0.6, "\(String(describing: progress)) at \(time)")
                XCTAssertEqual(arc.length, length, accuracy: 0.6, "\(String(describing: progress)) at \(time)")
            }
            XCTAssertEqual(degrees(motion, at: 7).length, 0)
            XCTAssertEqual(degrees(motion, at: 6).length, 0)
        }
        XCTAssertEqual(degrees(motion(nil), at: 1.25).length, 360, accuracy: 0.001)
        XCTAssertEqual(degrees(motion(nil), at: 2.5).length, 0)
        XCTAssertEqual(motion(nil, moving: false).arc(at: 0), motion(nil).arc(at: 0.708))
        XCTAssertEqual(motion(0.4, moving: false).arc(at: 0), motion(0.4).arc(at: 0))
    }

    func testAChangeKeepsTheTurnAndStartsTheArcAnew() {
        var motion = motion(nil)
        show(style(nil, lineWidth: 3), in: &motion, at: 1)
        XCTAssertEqual(motion.arc(at: 2), self.motion(nil).arc(at: 2))
        show(style(0.5, lineWidth: 3), in: &motion, at: 2)
        XCTAssertEqual(motion.arc(at: 2).end, 0)
        XCTAssertEqual(motion.arc(at: 3).start, 0)
        XCTAssertEqual(motion.arc(at: 3).end, 0.5, accuracy: 1e-9)
        XCTAssertEqual(motion.arc(at: 3).turn, self.motion(nil).arc(at: 3).turn)
        show(style(nil, lineWidth: 3), in: &motion, at: 4)
        XCTAssertEqual(motion.arc(at: 4).end, 0)
        XCTAssertEqual(motion.arc(at: 4.6).end, self.motion(nil).arc(at: 0.6).end, accuracy: 1e-9)
        XCTAssertEqual(motion.arc(at: 4.6).turn, self.motion(nil).arc(at: 4.6).turn)
    }

    func testOnlyAFullOrAnEmptyRingRests() {
        XCTAssertFalse(InfiniteProgressMotion().moves(at: 0))
        XCTAssertTrue(motion(nil).moves(at: 100))
        XCTAssertTrue(motion(0.4).moves(at: 100))
        XCTAssertTrue(motion(1).moves(at: 0.64))
        XCTAssertFalse(motion(1).moves(at: 0.65))
        XCTAssertFalse(motion(0).moves(at: 0))
        var leaving = motion(0.4)
        show(style(0), in: &leaving, at: 1)
        XCTAssertTrue(leaving.moves(at: 1.19))
        XCTAssertFalse(leaving.moves(at: 1.2))
    }
}
