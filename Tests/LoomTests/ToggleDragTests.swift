import LoomCore
import XCTest

final class ToggleDragTests: XCTestCase {
    private func drag(on: Bool = false) -> LoomToggleDrag { LoomToggleDrag(at: CGPoint(x: 100, y: 50), shown: on, value: on) }

    func testAPressThatHardlyMovesIsNotADrag() {
        var d = drag()
        XCTAssertFalse(d.move(to: CGPoint(x: 102, y: 52), unit: 1))
        XCTAssertFalse(d.isDragged)
        XCTAssertEqual(d.offset, 0)
        XCTAssertTrue(d.move(to: CGPoint(x: 100, y: 53), unit: 1))
        XCTAssertFalse(d.side)
        XCTAssertEqual(d.offset, 0)
        XCTAssertTrue(d.move(to: CGPoint(x: 101, y: 50), unit: 1), "a drag stays one when it comes back")
    }

    func testTheSideChangesPastTheMiddleOfTheTravel() {
        for on in [false, true] {
            for (dx, unit, turned) in [(6.9, 1.0, false), (7, 1, false), (7.1, 1, true), (13.9, 2, false), (14.1, 2, true), (-40, 1, false)] {
                var d = drag(on: on)
                d.move(to: CGPoint(x: 100 + (on ? -dx : dx), y: 50), unit: unit)
                XCTAssertEqual(d.side, on != turned, "\(on) \(dx) \(unit)")
                XCTAssertEqual(d.turns(to: d.side, from: on), turned, "\(on) \(dx) \(unit)")
            }
        }
    }

    func testAMirroredSwitchTurnsOnTowardsItsLeft() {
        var d = drag()
        d.move(to: CGPoint(x: 90, y: 50), unit: 1, mirrored: true)
        XCTAssertTrue(d.side)
        d.move(to: CGPoint(x: 110, y: 50), unit: 1, mirrored: true)
        XCTAssertFalse(d.side)
        XCTAssertLessThan(d.offset, 0)
    }

    func testTheKnobGivesWayButStaysCloseToItsSide() {
        var d = drag()
        var last: CGFloat = 0
        for dx in stride(from: 3.0, through: 7, by: 1) {
            d.move(to: CGPoint(x: 100 + dx, y: 50), unit: 1)
            XCTAssertEqual(d.offset, 3 * dx / (dx + 3), accuracy: 1e-9)
            XCTAssertGreaterThan(d.offset, last)
            last = d.offset
        }
        d.move(to: CGPoint(x: 114, y: 50), unit: 1)
        XCTAssertEqual(d.offset, 0, accuracy: 1e-9)
        d.move(to: CGPoint(x: 9999, y: 50), unit: 1)
        XCTAssertLessThan(d.offset, 3)
        d.move(to: CGPoint(x: -9999, y: 50), unit: 2)
        XCTAssertGreaterThan(d.offset, -6)
    }

    func testASwitchWithoutASizeStillFollowsTheDirection() {
        var d = drag()
        XCTAssertTrue(d.move(to: CGPoint(x: 104, y: 50), unit: 0))
        XCTAssertTrue(d.side)
        XCTAssertEqual(d.offset, 0)
    }

    func testTheLensOfAHeldSwitchGrowsAroundItsThumbAndHidesIt() {
        for unit in [1, 1.5] as [CGFloat] {
            let rest = LoomToggleDrag.lensPose(lifted: false, unit: unit, around: CGPoint(x: 30, y: 20))
            let held = LoomToggleDrag.lensPose(lifted: true, unit: unit, around: CGPoint(x: 30, y: 20))
            XCTAssertEqual(rest.frame, CGRect(x: 30 - 13 * unit, y: 20 - 8 * unit, width: 26 * unit, height: 16 * unit))
            XCTAssertEqual(held.frame, CGRect(x: 30 - 20 * unit, y: 20 - 12 * unit, width: 40 * unit, height: 24 * unit))
            XCTAssertEqual([rest.start, held.start], [rest.frame, rest.frame])
            XCTAssertEqual([rest.progress, held.progress], [0, 1])
            XCTAssertEqual([rest.thumbOpacity(covered: true), held.thumbOpacity(covered: true), held.thumbOpacity(covered: false)], [1, 0, 1])
        }
        XCTAssertEqual([0, 0.05, 0.1, 0.15, 0.2].map { (LoomToggleDrag.lift.progress(at: $0) * 100).rounded() }, [0, 13, 50, 87, 100])
    }

    func testAShownSideThatTheHostHasNotAnsweredYetIsTheOneToLeave() {
        var d = LoomToggleDrag(at: .zero, shown: true, value: false)
        d.move(to: CGPoint(x: -14, y: 0), unit: 1)
        XCTAssertFalse(d.side)
        XCTAssertTrue(d.turns(to: d.side, from: false))
        d.move(to: CGPoint(x: 1, y: 0), unit: 1)
        XCTAssertTrue(d.side)
        XCTAssertFalse(d.turns(to: d.side, from: false))
    }

    func testLightTrackAndFrames() {
        XCTAssertTrue(LoomToggleDrag.clampsLightTrack(red: 1, green: 1, blue: 1))
        XCTAssertTrue(LoomToggleDrag.clampsLightTrack(red: 0.9, green: 0.9, blue: 0.85))
        XCTAssertFalse(LoomToggleDrag.clampsLightTrack(red: 0.8, green: 0.8, blue: 0.8))
        XCTAssertFalse(LoomToggleDrag.clampsLightTrack(red: 1, green: 0.85, blue: 0.85))
        XCTAssertFalse(LoomToggleDrag.clampsLightTrack(red: 0.2, green: 0.56, blue: 0.92))

        let track = LoomToggleDrag.trackFrame(in: CGRect(x: 0, y: 0, width: 44, height: 24), unit: 1)
        XCTAssertEqual(track, CGRect(x: 0, y: 2, width: 44, height: 20))
        XCTAssertEqual(LoomToggleDrag.knobFrame(in: track, place: 0, lift: 0, offset: 0, unit: 1), CGRect(x: 2, y: 4, width: 26, height: 16))
        XCTAssertEqual(LoomToggleDrag.knobFrame(in: track, place: 1, lift: 1, offset: 2, unit: 1), CGRect(x: 11, y: 0, width: 40, height: 24))
    }
}
