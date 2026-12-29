import Foundation
import LoomCore
import XCTest

final class MetalGlassControlsTests: XCTestCase {
    func testSpringSettlesAndRetargetsFromVelocity() {
        var v = MetalGlassSpringValue(0)
        v.retarget(1, spring: .move, at: 0)
        XCTAssertEqual(v.value(at: 0), 0)
        XCTAssertGreaterThan(v.velocity(at: 0.05), 0)
        XCTAssertEqual(v.value(at: 2), 1, accuracy: 1e-6)
        let mid = v.value(at: 0.1), vel = v.velocity(at: 0.1)
        v.retarget(0, spring: .drop, at: 0.1)
        XCTAssertEqual(v.value(at: 0.1), mid, accuracy: 1e-12)
        XCTAssertEqual(v.velocity(at: 0.1), vel, accuracy: 1e-9)
        var u = MetalGlassSpringValue(1)
        u.retarget(0, spring: .flexPress, at: 0)
        XCTAssertLessThan((0..<200).map { u.value(at: Double($0) / 400) }.min() ?? 0, 0)
    }

    func testLayoutFollowsTheNativeRules() {
        let l = MetalGlassSegmentedLayout(labels: ["A", "Medium", "Much Longer Label"], advances: [8.6, 49.4, 117.2], size: .extraLarge)
        XCTAssertEqual(l.pillFrames[0].width, 28)
        XCTAssertEqual(l.textWidths[1], 51.5)
        XCTAssertEqual(l.pillFrames[1].minX, 4 + 28 + 5)
        XCTAssertEqual(l.controlSize.height, 36)
        XCTAssertEqual(l.pressedFrame(0, selected: 1).minX, l.pillFrames[0].minX - 1)
        XCTAssertEqual(l.pressedFrame(2, selected: 1).maxX, l.pillFrames[2].maxX + 2)
        XCTAssertEqual(l.lifted(l.pillFrames[1]).height, 28 * 1.5 + 2, accuracy: 1e-12)
        XCTAssertEqual(MetalGlassSegmentSize(name: "large"), .large)
        XCTAssertNil(MetalGlassSegmentSize(name: "huge"))
    }

    func testClickLiftsMovesAndSelectsOnRelease() {
        let l = MetalGlassSegmentedLayout(labels: ["One", "Two", "Three"], advances: [24, 25, 36], size: .extraLarge)
        let m = MetalGlassSegmentedLens(layout: l, selected: 0)
        var picked: [Int] = []
        m.onSelectionChange = { picked.append($0) }
        m.mouseDown(x: Double(l.pillFrames[2].midX), time: 10)
        XCTAssertEqual(m.state(at: 10.01).p, 0)
        XCTAssertGreaterThan(m.state(at: 10.2).p, 0.5)
        XCTAssertTrue(m.state(at: 10.2).lifted)
        m.mouseUp(x: Double(l.pillFrames[2].midX), time: 10.3)
        XCTAssertEqual(m.releasedSelection, 2)
        XCTAssertEqual(m.state(at: 10.303).selected, 0)
        let end = m.state(at: 12)
        XCTAssertEqual(end.selected, 2)
        XCTAssertEqual(picked, [2])
        XCTAssertEqual(end.p, 0)
        XCTAssertFalse(end.lifted)
        XCTAssertFalse(end.animating)
        XCTAssertEqual(end.rect, l.pillFrames[2])
    }

    func testReleaseNotifiesBeforeNextPressAndCanChangeSelection() {
        let layout = MetalGlassSegmentedLayout(labels: ["A", "B", "C"], advances: [20, 40, 60], size: .large)
        let lens = MetalGlassSegmentedLens(layout: layout)
        let x = Double(layout.pillFrames[2].midX)
        lens.latency.selectionJump = 0.001
        var changes: [Int] = []
        lens.onSelectionChange = { [unowned lens] index in
            XCTAssertFalse(lens.pressing)
            XCTAssertEqual(lens.selected, index)
            changes.append(index)
            lens.setSelected(1, animated: false, time: 0.101)
        }
        lens.mouseDown(x: x, time: 0)
        lens.mouseUp(x: x, time: 0.1)
        XCTAssertTrue(changes.isEmpty)
        lens.mouseDown(x: 4, time: 0.101)
        XCTAssertEqual(changes, [2])
        XCTAssertTrue(lens.pressing)
        XCTAssertEqual(lens.selected, 1)
        XCTAssertEqual(lens.state(at: 0.101).rect, layout.pillFrames[1])
        lens.cancel(time: 0.2)
        XCTAssertEqual(lens.state(at: 3).rect, layout.pillFrames[1])
        XCTAssertEqual(changes, [2])
    }

    func testFinishingAReleaseDoesNotFlushTheNextGestureInItsCallback() {
        let layout = MetalGlassSegmentedLayout(labels: ["A", "B", "C"], advances: [20, 40, 60], size: .large)
        let x = layout.pillFrames.map { Double($0.midX) }
        for press in [true, false] {
            let lens = MetalGlassSegmentedLens(layout: layout)
            var changes: [Int] = []
            lens.onSelectionChange = { [unowned lens] index in
                changes.append(index)
                guard index == 1 else { return }
                lens.mouseDown(x: x[2], time: 0.101)
                lens.mouseUp(x: x[2], time: 0.101)
            }
            lens.mouseDown(x: x[1], time: 0)
            lens.mouseUp(x: x[1], time: 0.1)
            if press { lens.mouseDown(x: x[0], time: 0.101) }
            else { lens.setSelected(0, animated: false, time: 0.101) }
            XCTAssertEqual(changes, [1])
            XCTAssertEqual(lens.selected, press ? 1 : 0)
            XCTAssertEqual(lens.pressing, press)
            XCTAssertEqual(lens.state(at: 0.107).selected, 2)
            XCTAssertEqual(changes, [1, 2])
        }
    }

    func testReplacingLayoutClearsPendingReleaseAndUsesMeasuredFrames() {
        let layout = MetalGlassSegmentedLayout(labels: ["A", "B", "C"], advances: [20, 40, 60], size: .large)
        let lens = MetalGlassSegmentedLens(layout: layout, selected: 2)
        lens.frameGrid = .init(origin: 0, period: 0.01)
        lens.onSelectionChange = { _ in XCTFail("A replaced layout has no pending release") }
        lens.pointerMoved(x: 5, time: 0)
        lens.mouseDown(x: 5, time: 0)
        lens.mouseUp(x: 5, time: 0.1)
        var next = MetalGlassSegmentedLayout(labels: ["X", "Y"], advances: [10, 55], size: .regular)
        next.pillFrames[1].origin.x += 3
        lens.setLayout(next)
        XCTAssertEqual(lens.selected, 1)
        XCTAssertEqual(lens.releasedSelection, 0)
        XCTAssertEqual(lens.state(at: 3).rect, next.pillFrames[1])
        lens.mouseDown(x: 5, time: 4)
        lens.mouseDragged(x: 45, time: 4.1)
        XCTAssertTrue(lens.state(at: 4.2).clonesGrouped)
        lens.setLayout(.init(labels: [], advances: [], size: .regular))
        XCTAssertFalse(lens.pressing)
        XCTAssertEqual(lens.state(at: 5).rect, .zero)
        XCTAssertFalse(lens.state(at: 5).animating)
    }

    func testLivePressWaitsForDeliveredFramesAcrossAStall() {
        let layout = MetalGlassSegmentedLayout(labels: ["A", "B"], advances: [20, 40], size: .large)
        let lens = MetalGlassSegmentedLens(layout: layout)
        var grid = MetalGlassSegmentedLens.FrameGrid(origin: 0, period: 0.01)
        grid.noteFrame(target: 0.01, timestamp: 0.009)
        lens.frameGrid = grid
        lens.mouseDown(x: 5, time: 0.001)
        grid.noteFrame(target: 0.05, timestamp: 0.049)
        lens.frameGrid = grid
        XCTAssertEqual(lens.state(at: 0.05).p, 0)
        grid.noteFrame(target: 0.09, timestamp: 0.089)
        lens.frameGrid = grid
        XCTAssertEqual(lens.state(at: 0.08).p, 0)
        grid.noteFrame(target: 0.10, timestamp: 0.099)
        lens.frameGrid = grid
        XCTAssertGreaterThan(lens.state(at: 0.10).p, 0)
    }

    func testAPressRightAfterAReleaseLiftsTheLensAgain() {
        let l = MetalGlassSegmentedLayout(labels: ["One", "Two", "Three"], advances: [24, 25, 36], size: .extraLarge)
        let centers = l.pillFrames.map { Double($0.midX) }
        for grid in [nil, MetalGlassSegmentedLens.FrameGrid(origin: 0, period: 1.0 / 60)] {
            for held in [0.1, 0.7, 1] {
                for pause in [0, 0.003, 0.015] {
                    for next in 0..<3 {
                        let m = MetalGlassSegmentedLens(layout: l, selected: 0)
                        m.frameGrid = grid
                        var picked: [Int] = []
                        m.onSelectionChange = { picked.append($0) }
                        m.mouseDown(x: centers[2], time: 0)
                        m.mouseUp(x: centers[2], time: held)
                        m.mouseDown(x: centers[next], time: held + pause)
                        let gesture = "segment \(next) pressed \(pause) s after a click of \(held) s, \(grid == nil ? "no" : "60 Hz") frames"
                        let pressed = m.state(at: held + 1)
                        XCTAssertGreaterThan(pressed.p, 0.99, gesture)
                        XCTAssertEqual(pressed.rect, l.lifted(l.pressedFrame(next, selected: 2)), gesture)
                        m.mouseUp(x: centers[next], time: held + 1)
                        XCTAssertEqual(m.state(at: held + 3).rect, l.pillFrames[next], gesture)
                        XCTAssertEqual(picked, next == 2 ? [2] : [2, next], gesture)
                    }
                }
            }
        }
    }

    func testASelectionSetRightAfterAReleaseOrACancelStays() {
        let l = MetalGlassSegmentedLayout(labels: ["One", "Two", "Three"], advances: [24, 25, 36], size: .extraLarge)
        let x2 = Double(l.pillFrames[2].midX)
        for held in [0.1, 0.7, 1] {
            for animated in [true, false] {
                for cancels in [false, true] {
                    let m = MetalGlassSegmentedLens(layout: l, selected: 0)
                    m.mouseDown(x: x2, time: 0)
                    if cancels { m.cancel(time: held) } else { m.mouseUp(x: x2, time: held) }
                    m.setSelected(1, animated: animated, time: held + 0.001)
                    let end = m.state(at: held + 2)
                    let change = "held \(held) s, animated \(animated), cancelled \(cancels)"
                    XCTAssertEqual(end.selected, 1, change)
                    XCTAssertEqual(end.rect, l.pillFrames[1], change)
                    XCTAssertFalse(end.lifted, change)
                }
            }
        }
    }

    func testHoverOverTheSelectedSegmentDoublesThePill() {
        let l = MetalGlassSegmentedLayout(labels: ["One", "Two", "Three"], advances: [24, 25, 36], size: .extraLarge)
        let m = MetalGlassSegmentedLens(layout: l, selected: 0)
        let x0 = Double(l.pillFrames[0].midX), x2 = Double(l.pillFrames[2].midX)
        XCTAssertEqual(m.state(at: 0.9).pillLayers, 1)
        XCTAssertTrue(m.pointerMoved(x: x0, time: 1))
        XCTAssertFalse(m.pointerMoved(x: x0 + 1, time: 1.01))
        XCTAssertEqual(m.state(at: 1.1).pillLayers, 2)
        XCTAssertFalse(m.state(at: 1.1).lifted)
        XCTAssertFalse(m.state(at: 1.1).animating)
        XCTAssertTrue(m.pointerMoved(x: x2, time: 1.2))
        XCTAssertEqual(m.state(at: 1.3).pillLayers, 1)
        m.mouseDown(x: x2, time: 2)
        XCTAssertEqual(m.state(at: 2.5).pillLayers, 1)
        m.mouseUp(x: x2, time: 3)
        XCTAssertEqual(m.state(at: 4).pillLayers, 2)
        XCTAssertTrue(m.pointerExited(time: 4.1))
        XCTAssertEqual(m.state(at: 4.2).pillLayers, 1)
        m.mouseDown(x: x2, time: 5)
        XCTAssertEqual(m.state(at: 5.5).pillLayers, 2)
        m.mouseUp(x: x2, time: 6)
        XCTAssertEqual(m.state(at: 7).pillLayers, 1)
    }

    func testDragTracksThePointerAndPicksTheSegmentUnderTheLens() {
        let l = MetalGlassSegmentedLayout(labels: ["One", "Two", "Three"], advances: [24, 25, 36], size: .extraLarge)
        let m = MetalGlassSegmentedLens(layout: l, selected: 0)
        let x0 = Double(l.pillFrames[0].midX), x2 = Double(l.pillFrames[2].midX)
        m.mouseDown(x: x0, time: 0)
        for i in 1...20 { m.mouseDragged(x: x0 + (x2 - x0) * Double(i) / 20, time: 0.3 + Double(i) * 0.01) }
        XCTAssertEqual(m.state(at: 0.52).rect.midX, l.lifted(l.pillFrames[0]).midX + x2 - x0, accuracy: 1)
        m.mouseUp(x: x2, time: 0.55)
        XCTAssertEqual(m.state(at: 3).selected, 2)
    }

    func testAReleaseRightAfterADragPicksTheSegmentTheDragReached() {
        let l = MetalGlassSegmentedLayout(labels: ["One", "Two", "Three"], advances: [24, 25, 36], size: .extraLarge)
        let x0 = Double(l.pillFrames[0].midX), x2 = Double(l.pillFrames[2].midX)
        for (pressX, dragTime) in [(x2, 0.01), (x2, 0.1), (x0, 0.5)] {
            for wait in [0, 0.0005, 0.05] {
                let m = MetalGlassSegmentedLens(layout: l, selected: 0)
                var picked: [Int] = []
                m.onSelectionChange = { picked.append($0) }
                m.mouseDown(x: pressX, time: 0)
                m.mouseDragged(x: x2 + 0.5, time: dragTime)
                m.mouseUp(x: x2 + 0.5, time: dragTime + wait)
                let gesture = "pressed at x \(pressX), dragged after \(dragTime) s, released \(wait) s later"
                XCTAssertEqual(m.releasedSelection, 2, gesture)
                XCTAssertEqual(m.state(at: 3).rect, l.pillFrames[2], gesture)
                XCTAssertEqual(picked, [2], gesture)
            }
        }
    }

    func testADragHeldWhileTheLensGrowsPicksTheSegmentUnderThePointer() {
        let l = MetalGlassSegmentedLayout(labels: ["One", "Two", "Three"], advances: [24, 25, 36], size: .extraLarge)
        let m = MetalGlassSegmentedLens(layout: l, selected: 0)
        let x = Double(l.pillFrames[1].maxX) - 7
        m.mouseDown(x: Double(l.pillFrames[2].midX), time: 0)
        m.mouseDragged(x: x, time: 0.05)
        m.mouseUp(x: x, time: 0.5)
        XCTAssertEqual(m.state(at: 3).selected, 1)
    }

    func testSteppedSpringClockReadsTheMiddleOfEach300HzStep() {
        var v = MetalGlassSpringValue(0, spring: .move)
        v.retarget(10, spring: .move, at: 1, quantum: 1.0 / 300)
        var c = MetalGlassSpringValue(0, spring: .move)
        c.retarget(10, spring: .move, at: 1)
        XCTAssertEqual(v.value(at: 1.001), c.value(at: 1 + 0.5 / 300), accuracy: 1e-12)
        XCTAssertEqual(v.value(at: 1.003), c.value(at: 1 + 0.5 / 300), accuracy: 1e-12)
        XCTAssertEqual(v.value(at: 1.004), c.value(at: 1 + 1.5 / 300), accuracy: 1e-12)
        let mid = v.value(at: 1.05)
        v.retarget(0, spring: .move, at: 1.05, quantum: 1.0 / 300)
        XCTAssertEqual(v.value(at: 1.05), c.value(at: 1.05), accuracy: 1e-12)
        XCTAssertNotEqual(mid, c.value(at: 1.05))
    }

    func testDragStretchesTheLensAboutItsLeadingSideAndReleasesFromRest() {
        let l = MetalGlassSegmentedLayout(labels: ["One", "Two", "Three"], advances: [24, 25, 36], size: .extraLarge)
        let m = MetalGlassSegmentedLens(layout: l, selected: 0)
        m.mouseDown(x: 30, time: 0)
        XCTAssertFalse(m.state(at: 0.3).clonesGrouped)
        var widest = 1.0
        var t = 0.3
        while t < 0.5 {
            m.mouseDragged(x: 30 + (t - 0.3) * 600, time: t)
            let st = m.state(at: t + 0.004)
            widest = max(widest, Double(st.lensScale.width))
            XCTAssertTrue(st.clonesGrouped)
            t += 1.0 / 120
        }
        XCTAssertGreaterThan(widest, 1.05)
        let st = m.state(at: 0.5)
        XCTAssertLessThan(Double(st.lensScale.height), 1)
        m.mouseUp(x: 150, time: 0.5)
        let rest = m.state(at: 2)
        XCTAssertEqual(Double(rest.lensScale.width), 1)
        XCTAssertFalse(rest.lifted)
        XCTAssertFalse(rest.clonesGrouped)
        XCTAssertEqual(rest.selected, 2)
    }

    func testThePressedFrameMovesTheOtherWayBelowExtraLarge() {
        for (size, sign) in [(MetalGlassSegmentSize.extraLarge, 1.0), (.large, -1), (.regular, -1)] {
            let l = MetalGlassSegmentedLayout(labels: ["One", "Two", "Three"], advances: [24, 25, 36], size: size)
            func shift(_ i: Int, _ selected: Int) -> [Double] {
                let r = l.pressedFrame(i, selected: selected), f = l.pillFrames[i]
                return [Double(r.minX - f.minX), Double(r.maxX - f.maxX)]
            }
            let xl = size == .extraLarge
            XCTAssertEqual(shift(1, 0), [sign, 0])
            XCTAssertEqual(shift(2, 0), [sign, xl ? 2 : 0])
            XCTAssertEqual(shift(0, 1), [-sign, 0])
            XCTAssertEqual(shift(2, 1), [0, xl ? 2 : 0])
            XCTAssertEqual(shift(0, 2), [-sign, xl ? -2 : 0])
            XCTAssertEqual(shift(1, 2), [0, xl ? -2 : 0])
            XCTAssertEqual(shift(1, 1), [0, 0])
        }
    }

    func testTransactionsCountDeliveredFrames() throws {
        let all = (0..<20).map { 1 + Double($0) * 0.00625 }
        func start(without lost: Set<Int>) throws -> Double {
            let grid = try XCTUnwrap(MetalGlassSegmentedLens.FrameGrid(targets: all.enumerated().filter { !lost.contains($0.offset) }.map(\.element)))
            return grid.deliveredTarget(after: all[4] + 0.0006, frames: 2)
        }
        XCTAssertEqual(try start(without: []), all[7], accuracy: 1e-9)
        XCTAssertEqual(try start(without: [6]), all[8], accuracy: 1e-9)
        XCTAssertEqual(try start(without: [6, 7]), all[9], accuracy: 1e-9)
        XCTAssertEqual(try start(without: [9]), all[7], accuracy: 1e-9)
        XCTAssertEqual(try start(without: [5]), all[7], accuracy: 1e-9)
    }

    func testDragStretchScalesThePressedSlotByOneAmount() {
        for (size, height) in [(MetalGlassSegmentSize.extraLarge, 36.0), (.large, 28), (.regular, 25)] {
            let l = MetalGlassSegmentedLayout(labels: ["One", "Two", "Three"], advances: [24, 25, 36], size: size)
            let m = MetalGlassSegmentedLens(layout: l, selected: 1)
            let x = Double(l.pillFrames[1].midX), slot = l.slotFrame(1), rest = l.lifted(l.pillFrames[1])
            m.mouseDown(x: x, time: 0)
            _ = m.state(at: 0.5)
            var widest = 0.0
            for i in 1...10 {
                let t = 0.5 + Double(i) * 0.00625
                m.mouseDragged(x: x + Double(i) * 2, time: t)
                let st = m.state(at: t + 0.002)
                let dx = Double(st.lensScale.width - 1) * Double(slot.width), dy = Double(1 - st.lensScale.height) * height
                XCTAssertEqual(dx, dy, accuracy: 1e-9)
                widest = max(widest, dx)
                let right = Double(st.rect.minX) + Double(slot.maxX - rest.minX) * Double(st.lensScale.width)
                XCTAssertEqual(right, Double(slot.maxX) + Double(i) * 2, accuracy: 0.3)
            }
            XCTAssertGreaterThan(widest, 0.5)
            XCTAssertLessThan(widest, 4.3)
        }
    }

    func testDragCentreSnapsToHalfPointsAndClampsHardToTheEndSegments() {
        let l = MetalGlassSegmentedLayout(labels: ["One", "Two", "Three"], advances: [24, 25, 36], size: .extraLarge)
        let m = MetalGlassSegmentedLens(layout: l, selected: 0)
        m.stretchEnabled = false
        m.mouseDown(x: 30, time: 0)
        m.mouseDragged(x: l.controlSize.width + 9, time: 0.4)
        let st = m.state(at: 0.41)
        let hi = l.lifted(l.pressedFrame(l.count - 1, selected: 0)).maxX
        XCTAssertEqual(Double(st.rect.maxX), Double(hi), accuracy: 0.05)
    }

    func testPressReplaysEveryDragWhenTheFrameGridArrives() {
        var grid = MetalGlassSegmentedLens.FrameGrid(origin: 0, period: 0.01)
        for k in 1...12 { grid.noteFrame(target: Double(k) / 100, timestamp: Double(k - 1) / 100) }
        func trace(grid: MetalGlassSegmentedLens.FrameGrid?) -> MetalGlassPress {
            var press = MetalGlassPress(width: 128, height: 36)
            press.frameGrid = grid
            press.press(at: .zero, time: 0)
            for k in 1...4100 {
                press.drag(to: CGPoint(x: Double(k % 60), y: 7), time: Double(k) / 100000)
            }
            press.endPress(at: press.pointer, time: 0.045)
            return press
        }
        let waiting = trace(grid: nil), expected = trace(grid: grid)
        var replay = waiting
        replay.follow(grid)
        XCTAssertNotEqual(waiting.scale.startTime, replay.scale.startTime)
        XCTAssertEqual(replay.scale, expected.scale)
        for k in 0...120 { XCTAssertEqual(replay.state(at: Double(k) / 300), expected.state(at: Double(k) / 300)) }
        XCTAssertNil(waiting.frameGrid)
    }

    func testLongPressDropsOnlyItsOwnCopyAndSkipsTheNextLift() {
        var held = MetalGlassPress(width: 230, height: 36)
        held.releaseCutoff = MetalGlassPress.releaseCutoff(width: 230)
        held.press(at: .zero, time: 0)
        var copy = held
        copy.endPress(at: .zero, time: 0.41)
        XCTAssertTrue(held.pressed)
        XCTAssertTrue(copy.droppedOnRelease)
        XCTAssertTrue(copy.nextPressUnanimated)
        copy.press(at: .zero, time: 0.42)
        XCTAssertFalse(copy.nextPressUnanimated)
        XCTAssertEqual(copy.scale.value(at: 0.42), held.pressedScale)
        XCTAssertFalse(held.droppedOnRelease)
    }

    func testSegmentQueriesRespectEditedFramesAndLabelCount() {
        var layout = MetalGlassSegmentedLayout(labels: ["a", "b"], advances: [12, 14, 16], size: .extraLarge)
        layout.pillFrames[1] = CGRect(x: 55, y: 6, width: 39, height: 22)
        layout.controlSize.width = 120
        layout.textWidths[1] = 15
        XCTAssertEqual(layout.pressedFrame(1, selected: 0), CGRect(x: 56, y: 6, width: 40, height: 22))
        XCTAssertEqual(layout.slotFrame(1).maxX, 120)
        XCTAssertEqual(layout.labelTextBox(1).minX, 67)
        XCTAssertEqual(layout.segment(atX: 56), 1)
    }

    func testPressGlowLevelsAndScale() {
        XCTAssertEqual(MetalGlassPress.pressedScale(width: 44, height: 44), 1 + 2.5 / 44, accuracy: 1e-12)
        XCTAssertEqual(MetalGlassPress.glowLevels(width: 151.5).little, 0.1132, accuracy: 1e-12)
        var p = MetalGlassPress(width: 200, height: 60)
        p.press(at: CGPoint(x: 100, y: 30), time: 1)
        XCTAssertEqual(p.state(at: 1.001).scale, 1)
        XCTAssertGreaterThan(p.state(at: 1.2).scale, 1.005)
        XCTAssertGreaterThan(p.state(at: 1.2).glowOpacity, 0)
        p.endPress(at: CGPoint(x: 100, y: 30), time: 1.3)
        XCTAssertFalse(p.state(at: 4).active)
    }

    func testTintRuleMatchesTheClosedForm() {
        let m = MetalGlassTintRule.matrix(color: [1, 0.219608, 0.235294, 1], dark: false, clear: false)
        XCTAssertEqual(m[18], 1)
        XCTAssertEqual(m[0] / m[1], 0.2126 / 0.7152, accuracy: 1e-9)
        let gray = MetalGlassTintRule.matrix(color: [0.5, 0.5, 0.5, 1], dark: false, clear: false)
        XCTAssertEqual(gray[1], 0)
        XCTAssertEqual(gray[0], gray[6])
        let nonKey = MetalGlassTintRule.matrix(color: [0.2, 0.78, 0.35, 1], dark: true, clear: false, keyWindow: false)
        XCTAssertEqual(nonKey[4], 0.1)
        XCTAssertEqual(MetalGlassControlScenes.names.count, 13)
        XCTAssertEqual(MetalGlassControlScenes.scene("xl_light_key")?.elements.first?.frame[3], 36)
        XCTAssertNotNil(MetalGlassControlScenes.scene("lens")?.foreground)
    }
}
