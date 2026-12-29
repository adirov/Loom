import Foundation
import LoomCore
import XCTest

final class SurfaceMenuInteractionTests: XCTestCase {
    private let button = CGPoint(x: 341, y: 305)

    private func menu(presented: Bool = false, reducesMotion: Bool = false) -> LoomSurfaceMenu {
        LoomSurfaceMenu(source: CGRect(x: 314, y: 278, width: 54, height: 54), destination: CGRect(x: 118, y: 278, width: 250, height: 230),
                        destinationRadius: 32, rowCount: 5, reducesMotion: reducesMotion, presented: presented)
    }

    func testSamplingACopyDoesNotAdvanceOrReconfigureTheLiveMenu() {
        var live = menu()
        live.open()
        var sample = live
        sample.advance(by: 0.4)
        sample.select(2)
        XCTAssertTrue(live.isPresented)
        XCTAssertEqual(live.time, 0)
        XCTAssertEqual(live.takeEvents(), [.opened])
        XCTAssertEqual(sample.takeEvents(), [.opened, .selected(2), .dismissed])
        var other = live
        other.settings.rowHeight = 20
        let point = CGPoint(x: 150, y: 340)
        XCTAssertEqual(other.row(at: point), 2)
        XCTAssertEqual(live.row(at: point), 1)
    }

    func testAQuickTapOpensOnReleaseAtTheUnpressedAnchor() {
        var value = menu()
        value.pointerDown(at: button)
        value.advance(by: 0.059)
        value.pointerUp(at: button)
        XCTAssertEqual(value.takeEvents(), [.opened])
        value.advance(by: 3)
        XCTAssertTrue(value.isAtRest)
        XCTAssertEqual(value.frame.morph.shape.rect.minX, 118, accuracy: 0.01)
        XCTAssertEqual(value.frame.morph.shape.rect.minY, 278, accuracy: 0.01)
    }

    func testThePressStarts25MillisecondsAfterTheTouch() {
        var value = menu()
        value.pointerDown(at: button)
        value.advance(by: 0.024)
        XCTAssertEqual(value.frame.morph.source.scale, 1)
        value.advance(by: 0.036)
        XCTAssertGreaterThan(value.frame.morph.source.scale, 1.01)
    }

    func testThePressStopsGrowingWhenTheMenuIsRequested() {
        var value = menu()
        value.pointerDown(at: button)
        value.advance(by: 0.059)
        value.pointerUp(at: button)
        let requested = value.frame.morph.source.scale
        value.advance(by: 0.039)
        XCTAssertGreaterThan(requested, 1.01)
        XCTAssertEqual(value.frame.morph.source.scale, requested, accuracy: 0.001)
    }

    func testTheTouchGlowWidensOnlyAfterTheFingerLeavesTheSlop() {
        for (finger, size, opacity) in [(CGPoint(x: 243, y: 393), 160.0, 0.5), (CGPoint(x: 243, y: 404), 320.0, 0.25)] {
            var value = menu(presented: true)
            value.pointerDown(at: CGPoint(x: 243, y: 393))
            value.advance(by: 0.1)
            value.pointerMoved(to: finger)
            value.advance(by: 3)
            XCTAssertEqual(value.frame.touchGlowSize, size, accuracy: 0.5, "\(finger)")
            XCTAssertEqual(value.frame.touchGlowOpacity, opacity, accuracy: 0.005, "\(finger)")
        }
    }

    func testReopeningKeepsTheClosingKickRunning() {
        var reopened = menu(presented: true)
        var closed = menu(presented: true)
        reopened.dismiss()
        closed.dismiss()
        reopened.advance(by: 0.12)
        closed.advance(by: 0.12)
        reopened.open()
        for duration in [0.04, 0.1] {
            reopened.advance(by: duration)
            closed.advance(by: duration)
        }
        let settings = LoomMorphSettings()
        let opening = settings.kickEjectee.offset(at: 0.1, speed: settings.speed)
        XCTAssertGreaterThan(abs(opening), 5)
        XCTAssertEqual(reopened.frame.morph.kick, closed.frame.morph.kick + opening, accuracy: 0.5)
    }

    func testAHoldOpensAt150MillisecondsAtThePressedAnchor() {
        var value = menu()
        value.pointerDown(at: button)
        value.advance(by: 0.149)
        XCTAssertFalse(value.isPresented)
        value.advance(by: 0.002)
        XCTAssertEqual(value.takeEvents(), [.opened])
        value.advance(by: 0.04)
        XCTAssertEqual(value.frame.morph.source.scale, 1.29, accuracy: 0.03)
        value.advance(by: 3)
        value.pointerUp(at: button)
        value.advance(by: 3)
        XCTAssertTrue(value.isPresented)
        XCTAssertEqual(value.takeEvents(), [])
        XCTAssertEqual(value.frame.morph.shape.rect.minX, 126, accuracy: 0.01)
        XCTAssertEqual(value.frame.morph.shape.rect.minY, 270, accuracy: 0.01)
    }

    func testReleasingOutsideTheButtonBeforeTheHoldDoesNothing() {
        var value = menu()
        value.pointerDown(at: button)
        value.advance(by: 0.1)
        value.pointerUp(at: CGPoint(x: 100, y: 700))
        value.advance(by: 3)
        XCTAssertFalse(value.isPresented)
        XCTAssertEqual(value.takeEvents(), [])
        XCTAssertEqual(value.frame.morph.source.size.width, 54, accuracy: 0.01)
    }

    func testMovingPastTheSlopBeforeTheHoldCancelsIt() {
        var value = menu()
        value.pointerDown(at: button)
        value.advance(by: 0.033)
        value.pointerMoved(to: CGPoint(x: 325, y: 305))
        value.advance(by: 1)
        XCTAssertFalse(value.isPresented)
        value.pointerUp(at: CGPoint(x: 325, y: 305))
        value.advance(by: 3)
        XCTAssertFalse(value.isPresented)
        XCTAssertEqual(value.takeEvents(), [])
        XCTAssertEqual(value.frame.morph.source.size.width, 54, accuracy: 0.1)
    }

    func testTheSlopIsASquare() {
        let cases: [(CGPoint, Bool)] = [(CGPoint(x: 351, y: 305), true), (CGPoint(x: 351, y: 315), true), (CGPoint(x: 332, y: 314), true),
                                        (CGPoint(x: 352, y: 305), false), (CGPoint(x: 341, y: 316), false), (CGPoint(x: 352, y: 316), false)]
        for (point, opens) in cases {
            var value = menu()
            value.pointerDown(at: button)
            value.advance(by: 0.033)
            value.pointerMoved(to: point)
            value.advance(by: 0.5)
            XCTAssertEqual(value.isPresented, opens, "\(point)")
        }
    }

    func testReturningWithinTheSlopAndReleasingOpens() {
        var value = menu()
        value.pointerDown(at: button)
        value.advance(by: 0.033)
        value.pointerMoved(to: CGPoint(x: 325, y: 305))
        value.advance(by: 0.033)
        value.pointerMoved(to: button)
        value.advance(by: 1)
        XCTAssertFalse(value.isPresented)
        value.pointerUp(at: button)
        XCTAssertEqual(value.takeEvents(), [.opened])
    }

    func testAReleaseJustOffTheButtonButWithinTheSlopOpens() {
        var value = menu()
        value.pointerDown(at: CGPoint(x: 366, y: 305))
        value.advance(by: 0.033)
        value.pointerUp(at: CGPoint(x: 374, y: 305))
        XCTAssertEqual(value.takeEvents(), [.opened])
    }

    func testTheHeldButtonStretchesTowardAFingerThatMovedAway() {
        let native: [(CGPoint, CGSize, CGPoint)] = [
            (CGPoint(x: 341, y: 605), CGSize(width: 62.45, height: 77.55), CGPoint(x: 341, y: 315.85)),
            (CGPoint(x: 181, y: 305), CGSize(width: 73.77, height: 66.23), CGPoint(x: 335.85, y: 305)),
            (CGPoint(x: 341, y: 225), CGSize(width: 68.39, height: 71.61), CGPoint(x: 341, y: 302.86)),
        ]
        for (finger, size, center) in native {
            var value = menu()
            value.pointerDown(at: button)
            value.advance(by: 0.033)
            value.pointerMoved(to: finger)
            value.advance(by: 2)
            let shape = value.frame.morph.source
            XCTAssertEqual(shape.size.width, size.width, accuracy: 0.2, "\(finger)")
            XCTAssertEqual(shape.size.height, size.height, accuracy: 0.2, "\(finger)")
            XCTAssertEqual(shape.center.x, center.x, accuracy: 0.2, "\(finger)")
            XCTAssertEqual(shape.center.y, center.y, accuracy: 0.2, "\(finger)")
            value.pointerUp(at: finger)
            value.advance(by: 3)
            XCTAssertTrue(value.isAtRest)
            XCTAssertEqual(value.frame.morph.source.size.height, 54, accuracy: 0.1)
            XCTAssertEqual(value.frame.morph.source.center.y, 305, accuracy: 0.1)
        }
    }

    func testTheHeldButtonStretchCountsTheDragFromWhereTheTouchStarted() {
        var value = menu()
        value.pointerDown(at: CGPoint(x: 320, y: 305))
        value.advance(by: 0.033)
        value.pointerMoved(to: CGPoint(x: 300, y: 305))
        value.advance(by: 2)
        XCTAssertEqual(value.frame.morph.source.center.x, 340.5, accuracy: 0.2)
        XCTAssertEqual(value.frame.morph.source.size.width, 70.4, accuracy: 0.2)
    }

    func testTheMenuGivesToADragByItsDistanceFromTheStartAndPastTheEdge() {
        let native: [(start: CGPoint, finger: CGPoint, scale: CGSize, shift: CGPoint)] = [
            (CGPoint(x: 243, y: 309), CGPoint(x: 243, y: 477), CGSize(width: 0.9951, height: 1.0049), CGPoint(x: 0, y: 1.14)),
            (CGPoint(x: 243, y: 309), CGPoint(x: 243, y: 600), CGSize(width: 0.9788, height: 1.0212), CGPoint(x: 0, y: 4.97)),
            (CGPoint(x: 243, y: 477), CGPoint(x: 243, y: 600), CGSize(width: 0.9837, height: 1.0163), CGPoint(x: 0, y: 3.81)),
            (CGPoint(x: 243, y: 477), CGPoint(x: 243, y: 309), CGSize(width: 0.9953, height: 1.0048), CGPoint(x: 0, y: -1.14)),
            (CGPoint(x: 243, y: 393), CGPoint(x: 40, y: 393), CGSize(width: 1.0158, height: 0.984), CGPoint(x: -4.15, y: 0)),
        ]
        for sample in native {
            var value = menu(presented: true)
            value.pointerDown(at: sample.start)
            value.pointerMoved(to: sample.finger)
            value.advance(by: 3)
            XCTAssertEqual(value.frame.stretch.width, sample.scale.width, accuracy: 6e-4, "\(sample.finger)")
            XCTAssertEqual(value.frame.stretch.height, sample.scale.height, accuracy: 6e-4, "\(sample.finger)")
            XCTAssertEqual(value.frame.morph.shape.center.x - 243, sample.shift.x, accuracy: 0.15, "\(sample.finger)")
            XCTAssertEqual(value.frame.morph.shape.center.y - 393, sample.shift.y, accuracy: 0.15, "\(sample.finger)")
        }
    }

    func testAFastDragAcrossRowsGivesAsMuchAsNativeDoes() {
        for (step, interval, peak) in [(6.0, 0.0327, 1.0082), (14, 0.0394, 1.0114), (28, 0.0433, 1.0172), (56, 0.0417, 1.0219)] {
            var value = menu(presented: true)
            value.pointerDown(at: CGPoint(x: 243, y: 309))
            value.advance(by: 0.6)
            var y = 309.0, highest = 1.0
            func watch(for duration: Double) {
                for _ in 0..<Int((duration * 1000).rounded()) {
                    value.advance(by: 0.001)
                    highest = max(highest, value.frame.stretch.height)
                }
            }
            while y + step <= 477 {
                y += step
                value.pointerMoved(to: CGPoint(x: 243, y: y))
                watch(for: interval)
            }
            watch(for: 0.4)
            XCTAssertEqual(highest, peak, accuracy: 0.0012, "\(step) points every \(interval) s")
            value.advance(by: 2)
            XCTAssertEqual(value.frame.stretch.height, 1 + (y - 309) / (148 * 230), accuracy: 2e-4)
        }
    }

    func testTheHighlightSlidesThroughAFastDragAndTheReleaseRowWins() {
        var value = menu(presented: true)
        value.pointerDown(at: CGPoint(x: 243, y: 309))
        value.advance(by: 0.5)
        var centers: [Double] = []
        for y in [365.0, 421, 477] {
            value.pointerMoved(to: CGPoint(x: 243, y: y))
            value.advance(by: 1.0 / 60)
            centers.append(value.frame.highlight.midY)
        }
        for (center, native) in zip(centers, [39.4, 70.5, 114.4]) { XCTAssertEqual(center, native, accuracy: 2) }
        _ = value.takeEvents()
        value.pointerUp(at: CGPoint(x: 243, y: 477))
        XCTAssertEqual(value.takeEvents(), [.selected(4), .dismissed])
    }

    func testTheHighlightWaitsWhileTheFingerStaysWithinTheSlop() {
        var value = menu(presented: true)
        value.pointerDown(at: CGPoint(x: 243, y: 309))
        value.pointerMoved(to: CGPoint(x: 251, y: 317))
        XCTAssertNil(value.highlightedRow)
        value.pointerMoved(to: CGPoint(x: 243, y: 321))
        XCTAssertEqual(value.highlightedRow, 0)
    }

    func testRowsReactToAHeldFingerOnceItLeavesTheSlop() {
        var value = menu()
        value.pointerDown(at: button)
        value.advance(by: 0.5)
        value.pointerMoved(to: CGPoint(x: 333, y: 313))
        XCTAssertNil(value.highlightedRow)
        value.pointerMoved(to: CGPoint(x: 325, y: 305))
        XCTAssertEqual(value.highlightedRow, 0)
        _ = value.takeEvents()
        value.pointerUp(at: CGPoint(x: 325, y: 305))
        XCTAssertEqual(value.takeEvents(), [.selected(0), .dismissed])
    }

    func testATouchOutsideTheOpenMenuDismissesAsSoonAsItMoves() {
        for (still, moved) in [(CGPoint(x: 60, y: 690), CGPoint(x: 60, y: 688)), (CGPoint(x: 67, y: 707), CGPoint(x: 69, y: 709))] {
            var value = menu(presented: true)
            value.pointerDown(at: CGPoint(x: 60, y: 700))
            value.advance(by: 0.4)
            value.pointerMoved(to: still)
            XCTAssertTrue(value.isPresented)
            value.pointerMoved(to: moved)
            XCTAssertFalse(value.isPresented)
            XCTAssertEqual(value.takeEvents(), [.dismissed])
            value.pointerMoved(to: CGPoint(x: 243, y: 393))
            value.pointerUp(at: CGPoint(x: 243, y: 393))
            XCTAssertNil(value.highlightedRow)
            XCTAssertEqual(value.takeEvents(), [])
        }
    }

    func testAStillPressOutsideStopsBeingATapAfterAWhile() {
        for (duration, dismisses) in [(1.4, true), (1.65, false)] {
            var value = menu(presented: true)
            value.pointerDown(at: CGPoint(x: 60, y: 700))
            value.advance(by: duration)
            value.pointerUp(at: CGPoint(x: 60, y: 700))
            XCTAssertEqual(value.isPresented, !dismisses, "held \(duration) s")
        }
    }

    func testDraggingFromTheButtonHighlightsAndSelectsARow() {
        var value = menu()
        value.pointerDown(at: button)
        value.advance(by: 0.5)
        value.pointerMoved(to: CGPoint(x: 340, y: 304))
        XCTAssertNil(value.highlightedRow)
        value.pointerMoved(to: CGPoint(x: 240, y: 301))
        XCTAssertEqual(value.highlightedRow, 0)
        value.advance(by: 1)
        XCTAssertEqual(value.frame.highlightOpacity, 1, accuracy: 0.01)
        XCTAssertEqual(value.frame.highlight.minY, 10, accuracy: 0.01)
        value.pointerMoved(to: CGPoint(x: 240, y: 370))
        value.advance(by: 1)
        XCTAssertEqual(value.highlightedRow, 2)
        XCTAssertEqual(value.frame.highlight.minY, 94, accuracy: 0.01)
        _ = value.takeEvents()
        value.pointerUp(at: CGPoint(x: 240, y: 370))
        XCTAssertEqual(value.takeEvents(), [.selected(2), .dismissed])
        XCTAssertEqual(value.frame.highlightOpacity, 0)
    }

    func testAQuickTapOnARowSelectsItWithoutShowingTheHighlight() {
        var value = menu(presented: true)
        value.pointerDown(at: CGPoint(x: 243, y: 393))
        value.advance(by: 0.08)
        XCTAssertEqual(value.frame.highlightOpacity, 0)
        value.pointerUp(at: CGPoint(x: 243, y: 393))
        XCTAssertEqual(value.takeEvents(), [.selected(2), .dismissed])
    }

    func testReleaseOutsideKeepsTheMenuAndATapOutsideDismissesIt() {
        var value = menu(presented: true)
        value.pointerDown(at: CGPoint(x: 243, y: 393))
        value.pointerMoved(to: CGPoint(x: 243, y: 800))
        XCTAssertNil(value.highlightedRow)
        value.pointerUp(at: CGPoint(x: 243, y: 800))
        XCTAssertTrue(value.isPresented)
        value.pointerDown(at: CGPoint(x: 60, y: 700))
        XCTAssertTrue(value.isPresented)
        value.pointerUp(at: CGPoint(x: 60, y: 700))
        XCTAssertFalse(value.isPresented)
    }

    func testTheStretchFollowsTheFingerAndSettlesBack() {
        var value = menu(presented: true)
        value.pointerDown(at: CGPoint(x: 243, y: 393))
        value.pointerMoved(to: CGPoint(x: 243, y: 908))
        value.advance(by: 1)
        let ey = 420.0 / 6000
        XCTAssertEqual(value.frame.stretch.height, 1 + ey, accuracy: 1e-3)
        XCTAssertEqual(value.frame.stretch.width, 1 - ey, accuracy: 1e-3)
        XCTAssertEqual(value.frame.morph.shape.center.y, 393 + 230 * ey * (1 + ey), accuracy: 0.1)
        value.pointerUp(at: CGPoint(x: 243, y: 908))
        value.advance(by: 3)
        XCTAssertTrue(value.isAtRest)
        XCTAssertEqual(value.frame.stretch.height, 1, accuracy: 1e-3)
        XCTAssertEqual(value.frame.morph.shape.center.y, 393, accuracy: 0.1)
    }

    func testDismissingMidOpenKeepsValueAndVelocity() {
        var value = menu()
        value.open()
        value.advance(by: 0.14)
        let before = value.frame.morph.progress
        value.advance(by: 0.001)
        let rate = (value.frame.morph.progress - before) / 0.001
        value.dismiss()
        value.advance(by: 0.039)
        let atRetarget = value.frame.morph.progress
        value.advance(by: 0.002)
        XCTAssertGreaterThan(rate, 0)
        XCTAssertGreaterThan(value.frame.morph.progress, atRetarget)
    }

    func testOneLargeStepEndsWhereManySmallStepsDo() {
        var once = menu(), often = menu()
        once.pointerDown(at: button)
        often.pointerDown(at: button)
        once.advance(by: 0.3)
        for _ in 0..<300 { often.advance(by: 0.001) }
        XCTAssertEqual(once.frame.morph.progress, often.frame.morph.progress, accuracy: 1e-6)
        XCTAssertEqual(once.frame.morph.source.scale, often.frame.morph.source.scale, accuracy: 1e-6)
    }

    func testTheCaptionNeverJumpsWhenTheDirectionReverses() {
        var reversals = 0
        for opening in [true, false] {
            for milliseconds in 1...600 {
                var value = menu(presented: !opening)
                value.toggle()
                value.advance(by: Double(milliseconds) / 1000)
                let progress = value.frame.morph.progress
                guard progress >= 0.75, progress <= 1 else { continue }
                reversals += 1
                value.toggle()
                var shown = value.frame.captionOpacity
                for _ in 0..<90 {
                    value.advance(by: 1.0 / 60)
                    XCTAssertLessThanOrEqual(abs(value.frame.captionOpacity - shown), 0.2 + 1e-9, "opening \(opening) after \(milliseconds) ms")
                    shown = value.frame.captionOpacity
                }
            }
        }
        XCTAssertGreaterThan(reversals, 100)
    }

    func testTheCaptionFollowsTheMeasuredFadesWhenUninterrupted() {
        for opening in [true, false] {
            var value = menu(presented: !opening)
            value.toggle()
            for _ in 0..<90 {
                value.advance(by: 1.0 / 60)
                let progress = value.frame.morph.progress
                let showsOpening = value.morph.isPresented
                let expected = showsOpening ? (0.94 - progress) / 0.06 : (0.97 - progress) / 0.19
                guard value.frame.showsMenu else { continue }
                XCTAssertEqual(value.frame.captionOpacity, min(1, max(0, expected)), accuracy: 1e-9)
            }
        }
    }

    func testReducedMotionFadesInPlaceWithoutScaling() {
        var value = menu(reducesMotion: true)
        value.pointerDown(at: button)
        value.advance(by: 0.1)
        XCTAssertEqual(value.frame.morph.source.size.width, 54, accuracy: 1e-9)
        value.advance(by: 0.2)
        let frame = value.frame
        XCTAssertEqual(frame.morph.shape.rect, CGRect(x: 118, y: 278, width: 250, height: 230))
        XCTAssertGreaterThan(frame.menuOpacity, 0)
        XCTAssertLessThan(frame.menuOpacity, 1)
        value.pointerUp(at: button)
        value.advance(by: 3)
        XCTAssertEqual(value.frame.menuOpacity, 1, accuracy: 0.01)
        XCTAssertFalse(value.frame.showsSource)
        value.dismiss()
        value.advance(by: 3)
        XCTAssertFalse(value.frame.showsMenu)
        XCTAssertEqual(value.frame.sourceOpacity, 1, accuracy: 0.01)
    }
}
