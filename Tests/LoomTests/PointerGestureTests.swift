import Foundation
import LoomCompiler
import XCTest
@testable import LoomCore

final class PointerGestureTests: XCTestCase {
    private let inside = CGPoint(x: 130, y: 70)
    private let outside = CGPoint(x: 350, y: 250)

    private func surface(_ handlers: String, rightToLeft: Bool = false) throws -> GestureSurface {
        try GestureSurface("""
        state log = []
        state scale = 1.0
        state angle = 0.0
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 80, height: 60).margin(leading: 100, top: 50)
                \(handlers)
        }
        """, rightToLeft: rightToLeft)
    }

    func testADragReportsItsPathOnceItPassesTheThreshold() throws {
        let host = try surface(".onDrag { log = log + [[dx, dy, x, y, vx, vy, began, ended]] }")
        host.gestureMouseDown(inside, time: 1)
        XCTAssertFalse(host.gestureMouseDragged(CGPoint(x: 132, y: 70), time: 1.25))
        XCTAssertFalse(host.gestures.isActive)
        XCTAssertTrue(host.gestureMouseDragged(CGPoint(x: 150, y: 90), time: 1.3125))
        XCTAssertTrue(host.gestures.isActive)
        XCTAssertFalse(host.tracksPointer)
        XCTAssertTrue(host.gestureMouseUp(CGPoint(x: 170, y: 90), time: 1.375))
        XCTAssertEqual(host.list("log"), [
            .list([.double(20), .double(20), .double(30), .double(20), .double(288), .double(320), .bool(true), .bool(false)]),
            .list([.double(40), .double(20), .double(30), .double(20), .double(320), .double(0), .bool(false), .bool(true)]),
        ])
        XCTAssertNil(host.gestures.drag)
        XCTAssertEqual(host.finishedDrags, 1)
    }

    func testAClickOnADragSurfaceIsNotADrag() throws {
        let host = try surface(".onDrag { log = log + [dx] }")
        host.gestureMouseDown(inside)
        XCTAssertFalse(host.gestureMouseUp(inside))
        XCTAssertEqual(host.list("log"), [])
        XCTAssertEqual(host.finishedDrags, 1)
        host.gestureMouseDown(outside)
        XCTAssertNil(host.gestures.drag)
        XCTAssertFalse(host.gestureMouseUp(outside))
        XCTAssertEqual(host.finishedDrags, 1)
    }

    func testADragNamesTheHeldModifiers() throws {
        let host = try surface(".onDrag { log = modifiers }")
        host.heldModifiers = [.control, .shift, .command, .option]
        host.gestureMouseDown(inside)
        XCTAssertTrue(host.gestureMouseDragged(outside))
        XCTAssertEqual(host.list("log"), ["shift", "cmd", "option", "ctrl"])
        host.heldModifiers = [.option]
        XCTAssertTrue(host.gestureMouseUp(outside))
        XCTAssertEqual(host.list("log"), ["option"])
    }

    func testRightToLeftMirrorsTheHorizontalAxis() throws {
        let host = try surface(".onDrag { log = [dx, x, vx] }", rightToLeft: true)
        let frame = host.rect(of: try XCTUnwrap(host.runtime.root.layoutChildren.first))
        XCTAssertEqual(frame.minX, 220)
        host.gestureMouseDown(CGPoint(x: frame.minX + 10, y: frame.midY), time: 1)
        XCTAssertTrue(host.gestureMouseDragged(CGPoint(x: frame.minX + 30, y: frame.midY), time: 1.0625))
        XCTAssertEqual(host.list("log"), [.double(-20), .double(70), .double(-320)])
    }

    func testADragAndAPressFollowTheirLazyRow() throws {
        let host = try GestureSurface("""
        state items = map(range(0, 300), i => ["id": i, "v": i])
        state log = []
        state released = -1
        ScrollView {
            LazyGrid(columns: 3, spacing: 2, cellHeight: 60) {
                for it in items key it.id {
                    Rect().fillWidth().frame(height: 60)
                        .onPress { if !pressed { released = it.v } }
                        .onDrag { log = log + [it.v] }
                }
            }
        }
        """)
        let start = CGPoint(x: 20, y: 20)
        host.pressBegin(at: start)
        host.gestureMouseDown(start)
        XCTAssertTrue(host.gestureMouseDragged(CGPoint(x: 40, y: 20)))
        host.runtime.set("items", .list((0..<300).map { .record(["id": .int($0), "v": .int($0 + 1000)]) }))
        host.updateNow()
        let neighbour = try XCTUnwrap(host.hit(host.runtime.root, CGPoint(x: 200, y: 20)) { $0.style.onDrag != nil }?.0)
        XCTAssertFalse(neighbour === host.gestures.drag?.target.element)
        host.gestures.drag?.target.element = neighbour
        XCTAssertTrue(host.gestureMouseDragged(CGPoint(x: 60, y: 30)))
        host.gestures.drag?.target.element = nil
        XCTAssertTrue(host.gestureMouseUp(CGPoint(x: 60, y: 30)))
        host.gestures.press?.element = neighbour
        host.pressEnd(at: CGPoint(x: 60, y: 30))
        XCTAssertEqual(host.list("log"), [.int(0), .int(1000), .int(1000)])
        XCTAssertEqual(host.number("released"), 1000)
    }

    func testADragFinishesOnItsOwnRowWhenTheKeyIsGone() throws {
        let host = try GestureSurface("""
        state items = [1, 2, 3]
        state log = []
        ScrollView {
            List(spacing: 0) { for it in items key it { Rect().fillWidth().frame(height: 40).onDrag { log = log + [it] } } }
        }
        """)
        host.gestureMouseDown(CGPoint(x: 20, y: 60))
        XCTAssertTrue(host.gestureMouseDragged(CGPoint(x: 40, y: 60)))
        host.runtime.set("items", .list([.int(1), .int(3)]))
        host.updateNow()
        XCTAssertTrue(host.gestureMouseUp(CGPoint(x: 60, y: 60)))
        XCTAssertEqual(host.list("log"), [.int(2), .int(2)])
    }

    func testAPinchDuringADragStaysWithTheDraggedElement() throws {
        let host = try surface("""
        .onDrag { }
        .onMagnify { scale = scale * (1.0 + magnification); log = log + [ended] }
        .onRotate { angle = angle + degrees }
        """)
        host.gestureMouseDown(inside)
        let monitor = try XCTUnwrap(host.monitors.first)
        XCTAssertTrue(host.gestures.pinchMonitor === monitor)
        XCTAssertTrue(monitor.handle(LoomPinchEvent(kind: .magnify, location: outside, phase: .began, amount: 1)))
        XCTAssertTrue(monitor.handle(LoomPinchEvent(kind: .magnify, location: outside, phase: .ended, amount: 0)))
        XCTAssertTrue(monitor.handle(LoomPinchEvent(kind: .rotate, location: outside, phase: .began, amount: 30)))
        XCTAssertTrue(monitor.handle(LoomPinchEvent(kind: .rotate, location: outside, phase: .cancelled, amount: -10)))
        XCTAssertEqual(host.number("scale"), 2)
        XCTAssertEqual(host.number("angle"), 20)
        XCTAssertEqual(host.list("log"), [.bool(false), .bool(true)])
        XCTAssertFalse(monitor.isCancelled)
        host.endPinchRouting()
        XCTAssertTrue(monitor.isCancelled)
        XCTAssertNil(host.gestures.pinchMonitor)
        XCTAssertNil(host.gestures.drag)
        XCTAssertEqual(host.monitors.count, 1)
    }

    func testCancellingEndsAnUnfinishedPinchAndRotationOnce() throws {
        let host = try surface("""
        .onMagnify { log = log + [[magnification, ended, x, y, cancelled]] }
        .onRotate { log = log + [[degrees, ended, x, y, cancelled]] }
        """)
        XCTAssertTrue(host.gestureMagnify(at: inside, phase: .began, magnification: 1))
        XCTAssertTrue(host.gestureRotate(at: inside, phase: .began, degrees: 30))
        host.cancelScrollGestures()
        host.cancelScrollGestures()
        XCTAssertEqual(host.list("log"), [
            .list([.double(1), .bool(false), .double(30), .double(20), .bool(false)]),
            .list([.double(30), .bool(false), .double(30), .double(20), .bool(false)]),
            .list([.double(0), .bool(true), .double(30), .double(20), .bool(true)]),
            .list([.double(0), .bool(true), .double(30), .double(20), .bool(true)]),
        ])
        XCTAssertFalse(host.gestures.isActive)
    }

    func testPinchesAreNotMonitoredWithoutAWindow() throws {
        let host = try surface(".onDrag { }.onMagnify { scale = scale * (1.0 + magnification) }")
        host.isInWindow = false
        host.gestureMouseDown(inside)
        XCTAssertNotNil(host.gestures.drag)
        XCTAssertTrue(host.monitors.isEmpty)
        host.endPinchRouting()
        XCTAssertFalse(host.gestureMagnify(at: outside, phase: .began, magnification: 1))
        XCTAssertFalse(host.gestureMagnify(at: inside, phase: .changed, magnification: 1))
        XCTAssertFalse(host.gestureMagnify(at: inside, phase: .ended, magnification: 0))
        XCTAssertTrue(host.gestureMagnify(at: inside, phase: .began, magnification: 1))
        XCTAssertEqual(host.number("scale"), 2)
    }

    func testAScrollKeepsItsTargetThroughItsPhasesAndMomentum() throws {
        let host = try surface(".onScroll { log = log + [[phase, momentumPhase, dy, x, modifiers]] }")
        func scroll(_ p: CGPoint, _ phase: LoomEventPhase, momentum: LoomEventPhase = [], dy: CGFloat, modifiers: LoomModifierFlags = []) -> Bool {
            host.gestureScroll(at: p, phase: phase, momentum: momentum, dx: 0, dy: dy, timestamp: 1, modifiers: modifiers)
        }
        XCTAssertFalse(scroll(inside, .mayBegin, dy: 0))
        XCTAssertTrue(scroll(inside, .began, dy: 1, modifiers: .shift))
        XCTAssertTrue(scroll(outside, .changed, dy: 2))
        XCTAssertTrue(scroll(outside, .ended, dy: 3))
        XCTAssertNil(host.gestures.scroll.target)
        XCTAssertTrue(scroll(outside, [], momentum: .began, dy: 4))
        XCTAssertTrue(scroll(outside, [], momentum: .changed, dy: 5))
        XCTAssertTrue(scroll(outside, [], momentum: .ended, dy: 6))
        XCTAssertFalse(scroll(inside, [], momentum: .changed, dy: 7))
        XCTAssertFalse(scroll(outside, [], dy: 8))
        let rows = host.list("log").compactMap { row -> [Value]? in
            if case let .list(items) = row { return items }
            return nil
        }
        XCTAssertEqual(rows.map { $0[0] }, ["began", "changed", "ended", "", "", ""])
        XCTAssertEqual(rows.map { $0[1] }, ["", "", "", "began", "changed", "ended"])
        XCTAssertEqual(rows.map { $0[2].asDouble }, [1, 2, 3, 4, 5, 6])
        XCTAssertEqual(rows.map { $0[3].asDouble }, [30, 250, 250, 250, 250, 250])
        XCTAssertEqual(rows.map { $0[4] }, [["shift"], [], [], [], [], []])
    }

    func testCancellingReportsTheUnfinishedScrollOnce() throws {
        let host = try surface(".onScroll { log = log + [phase] }")
        XCTAssertTrue(host.gestureScroll(at: inside, phase: .began, momentum: [], dx: 0, dy: 1, timestamp: 1))
        host.cancelScrollGestures()
        host.cancelScrollGestures()
        XCTAssertEqual(host.list("log"), ["began", "cancelled"])
        XCTAssertFalse(host.gestures.scroll.isResolved)
    }

    func testASurfaceYieldsToTheControlsAboveIt() throws {
        let host = try GestureSurface("""
        state log = []
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 400, height: 300)
                .onDrag { }
                .onPress { log = log + [pressed] }
                .onScroll { }
                .yieldsToControls(true)
            Rect().frame(width: 80, height: 60).margin(leading: 100, top: 50).onTap { }
            ScrollView { Rect().frame(width: 80, height: 400) }.frame(width: 80, height: 100).margin(leading: 250, top: 50)
        }
        """)
        let list = CGPoint(x: 280, y: 90)
        host.gestureMouseDown(inside)
        XCTAssertNil(host.gestures.drag)
        host.pressBegin(at: inside)
        XCTAssertNil(host.gestures.press)
        XCTAssertTrue(host.gestureScroll(at: inside, phase: [], momentum: [], dx: 0, dy: 1, timestamp: 1))
        host.gestureMouseDown(list)
        XCTAssertNil(host.gestures.drag)
        XCTAssertFalse(host.gestureScroll(at: list, phase: [], momentum: [], dx: 0, dy: 1, timestamp: 1))
        host.gestureMouseDown(outside)
        XCTAssertNotNil(host.gestures.drag)
        host.pressBegin(at: outside)
        host.pressEnd(at: nil)
        XCTAssertEqual(host.list("log"), [.bool(true), .bool(false)])
    }

    func testDetachedBusyDisabledAndPostCancelGesturesStop() throws {
        let host = try GestureSurface("state shown = true\nstate locked = false\nstate log = []\nZStack(alignment: .topLeading) { if shown { Rect().frame(width: 100, height: 100).busy(locked).disabled(locked).onPress { log = log + [\"p\"] }.onDrag { log = log + [\"d\"] }.onMagnify { log = log + [\"m\"] }.onScroll { log = log + [\"s\"] } }; Rect().frame(width: 100, height: 100).margin(leading: 120).onMagnify { log = log + [\"other\"] } }")
        let a = CGPoint(x: 50, y: 50), b = CGPoint(x: 150, y: 50)
        host.pressBegin(at: a)
        host.gestureMouseDown(a)
        XCTAssertTrue(host.gestureMouseDragged(CGPoint(x: 70, y: 50)))
        XCTAssertTrue(host.gestureScroll(at: a, phase: .began, momentum: [], dx: 0, dy: 1, timestamp: 1))
        host.runtime.set("locked", .bool(true))
        host.updateNow()
        XCTAssertFalse(host.gestureScroll(at: a, phase: .changed, momentum: [], dx: 0, dy: 2, timestamp: 2))
        XCTAssertTrue(host.gestureMagnify(at: b, phase: .began, magnification: 0.1))
        XCTAssertTrue(host.gestureMagnify(at: b, phase: .cancelled, magnification: 0))
        XCTAssertFalse(host.gestureMagnify(at: b, phase: .changed, magnification: 0.2))
        host.runtime.set("shown", .bool(false))
        host.updateNow()
        XCTAssertFalse(host.gestureMouseDragged(CGPoint(x: 80, y: 50)))
        XCTAssertFalse(host.gestureMouseUp(CGPoint(x: 80, y: 50)))
        host.pressEnd(at: b)
        XCTAssertNil(host.gestures.press)
        XCTAssertEqual(host.list("log"), ["p", "d", "s", "other", "other"])
    }
}
