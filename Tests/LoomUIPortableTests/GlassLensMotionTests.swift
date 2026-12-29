@testable import LoomCore
@testable import LoomUI
import XCTest

final class GlassLensMotionTests: XCTestCase {
    func testLiveMotionWaitsForItsFrameEvenWithATimerTick() {
        var grid = MetalGlassSegmentedLens.FrameGrid(origin: 0, period: 0.01)
        grid.noteFrame(target: 0.01, timestamp: 0)
        let receipt = 0.012
        let target = grid.target(after: receipt, frames: 0)
        XCTAssertNil(GlassLensMotion.startTime(receipt: receipt, replaying: false, grid: grid, timerTime: 9))
        grid.noteFrame(target: target, timestamp: target - grid.period)
        XCTAssertEqual(GlassLensMotion.startTime(receipt: receipt, replaying: false, grid: grid, timerTime: 9), target)
    }

    func testReplayUsesTheReceiptAndTimerWaitsForItsFirstTick() {
        let grid = MetalGlassSegmentedLens.FrameGrid(origin: 0, period: 0.01)
        XCTAssertEqual(GlassLensMotion.startTime(receipt: 1, replaying: true, grid: grid, timerTime: 3), 1)
        XCTAssertNil(GlassLensMotion.startTime(receipt: 1, replaying: false, grid: nil, timerTime: nil))
        XCTAssertEqual(GlassLensMotion.startTime(receipt: 1, replaying: false, grid: nil, timerTime: 3), 3)
    }

    func testMovingByMoreThanAPointOverridesLiftAndDrop() {
        XCTAssertEqual(GlassLensMotion.spring(centerDelta: 1, from: 0, to: 1), .lift)
        XCTAssertEqual(GlassLensMotion.spring(centerDelta: -1, from: 1, to: 0), .drop)
        XCTAssertEqual(GlassLensMotion.spring(centerDelta: 1.01, from: 0, to: 1), .move)
        XCTAssertEqual(GlassLensMotion.spring(centerDelta: -1.01, from: 1, to: 0), .move)
        XCTAssertEqual(GlassLensMotion.spring(centerDelta: 0, from: 0.5, to: 0.5), .move)
    }

    private let big = CGSize(width: 94.6667, height: 70)

    private func shape(_ flex: GlassLensFlex, at time: Double) -> (width: Double, height: Double, shift: Double) {
        let frame = flex.apply(to: CGRect(x: -50, y: -50, width: 100, height: 100), at: time)
        XCTAssertEqual(Double(frame.midY), 0, accuracy: 1e-9)
        return (Double(frame.width) / 100, Double(frame.height) / 100, Double(frame.midX))
    }

    func testALensFollowsTheShapesRecordedFromApple() {
        let centers = [248.33, 237.33, 224.85, 210.64, 196.08, 182.11, 169.29], widths = [1, 1.0055, 1.0194, 1.0385, 1.0605, 1.0838, 1.1061]
        let heights = [1, 0.9926, 0.9738, 0.9479, 0.9181, 0.8867, 0.8556], shifts = [0, -0.26, -0.93, -1.89, -3.04, -4.3, -5.55]
        var flex = GlassLensFlex()
        for (index, center) in centers.enumerated() {
            let time = Double(index) / 60, now = shape(flex, at: time)
            XCTAssertEqual(now.width, widths[index], accuracy: 0.0005)
            XCTAssertEqual(now.height, heights[index], accuracy: 0.0005)
            XCTAssertEqual(now.shift, shifts[index], accuracy: 0.02)
            flex.follow(center + now.shift, from: 111.67, size: big, lifted: true, at: time, period: 1.0 / 60)
        }
    }

    func testThePushPastALimitGrowsSlowerAndStopsAThirdOfTheRangeBeyondIt() {
        let range = 0.75...1.15
        XCTAssertEqual(GlassLensFlex.soft(1.1, in: range), 1.1)
        XCTAssertEqual(GlassLensFlex.soft(100, in: range), 1.15 + 0.4 / 3, accuracy: 1e-9)
        XCTAssertEqual(GlassLensFlex.soft(-100, in: range), 0.75 - 0.4 / 3, accuracy: 1e-9)
        XCTAssertLessThan(GlassLensFlex.soft(1.2, in: range), 1.18)
    }

    func testALensMovedByCodeKeepsItsShape() {
        var flex = GlassLensFlex()
        for frame in 0..<30 { flex.follow(Double(frame * frame), from: 0, size: big, lifted: false, at: Double(frame) / 60, period: 1.0 / 60) }
        let end = shape(flex, at: 0.5)
        XCTAssertEqual([end.width, end.height, end.shift], [1, 1, 0])
        XCTAssertTrue(flex.isSettled(at: 0.5))
    }

    func testTheSquashDiesOutOnceTheLensStops() {
        var flex = GlassLensFlex()
        for frame in 0..<12 { flex.follow(Double(frame * 12), from: 140, size: big, lifted: true, at: Double(frame) / 60, period: 1.0 / 60) }
        XCTAssertFalse(flex.isSettled(at: 0.2))
        for frame in 12..<150 { flex.follow(140, from: 140, size: big, lifted: frame < 30, at: Double(frame) / 60, period: 1.0 / 60) }
        XCTAssertTrue(flex.isSettled(at: 2.5))
        let rest = CGRect(x: 10, y: 4, width: 66.4, height: 40)
        XCTAssertEqual(flex.apply(to: rest, at: 2.5), rest)
    }

    func testTheBarStretchesAQuarterAsMuchInsideAsBeyondItsEdge() {
        let size = CGSize(width: 354, height: 62), start = CGPoint(x: 317, y: 31)
        let rest = LoomGlassTouchPlan.barStretch(size: size, start: start, point: start)
        XCTAssertEqual(rest.scaleX, 1 + LoomGlassTouchPlan.barLift(height: 62) / 354, accuracy: 1e-9)
        XCTAssertEqual([rest.scaleY, rest.tx, rest.ty], [rest.scaleX, 0, 0])
        let inside = LoomGlassTouchPlan.barStretch(size: size, start: start, point: CGPoint(x: 249, y: 31))
        XCTAssertEqual(inside.scaleX - rest.scaleX, 0.0019, accuracy: 0.0001)
        XCTAssertEqual(inside.scaleY - rest.scaleY, -0.0019, accuracy: 0.0001)
        XCTAssertEqual(inside.tx, -0.68, accuracy: 0.02)
        let edge = LoomGlassTouchPlan.barStretch(size: size, start: start, point: CGPoint(x: 0, y: 31))
        let beyond = LoomGlassTouchPlan.barStretch(size: size, start: start, point: CGPoint(x: -68, y: 31))
        XCTAssertEqual(beyond.tx - edge.tx, 4 * inside.tx, accuracy: 1e-9)
    }

    private typealias Grid = MetalGlassSegmentedLens.FrameGrid

    private let rest = CGRect(x: 10, y: 4, width: 40, height: 20), lifted = CGRect(x: 2, y: -4, width: 56, height: 36)

    private func numbers(_ frame: CGRect) -> [Double] { [frame.minX, frame.minY, frame.width, frame.height].map { Double($0) } }

    private func assert(_ springs: LoomGlassLensSprings, follow expected: [MetalGlassSpringValue], from start: Double, line: UInt = #line) {
        for time in stride(from: start, to: start + 1, by: 0.013) {
            let shown = numbers(springs.frame(at: time, grid: nil)) + [springs.progress(at: time, grid: nil)]
            var values = expected.map { $0.value(at: time) }
            values[2] = max(0, values[2])
            values[3] = max(0, values[3])
            values[4] = min(1, max(0, values[4]))
            for (a, b) in zip(shown, values) { XCTAssertEqual(a, b, accuracy: 1e-9, line: line) }
            XCTAssertEqual(springs.isSettled(at: time), expected.allSatisfy { $0.isSettled(at: time) }, line: line)
        }
    }

    func testAPlacedLensRestsAtOnce() {
        var springs = LoomGlassLensSprings()
        XCTAssertFalse(springs.isPlaced)
        springs.move(to: lifted, progress: 1, receipt: 0)
        springs.place(rest, progress: 0.5)
        XCTAssertTrue(springs.isPlaced)
        XCTAssertTrue(springs.isSettled(at: 0), "a placed lens drops what was waiting")
        XCTAssertEqual(springs.frame(at: 3, grid: nil), rest)
        XCTAssertEqual(springs.progress(at: 3, grid: nil), 0.5)
        springs.remove()
        XCTAssertFalse(springs.isPlaced)
    }

    func testPresentationPreservesCopiesAndMatchesIndividualSamples() {
        var source = LoomGlassLensSprings(followsTabs: true)
        source.place(rest, progress: 0)
        source.move(to: lifted.offsetBy(dx: 120, dy: 0), progress: 1, receipt: 1)
        var desktop = source, host = source, reference = source
        let grid = Grid(origin: 0, period: 1.0 / 60)
        for index in 0...120 {
            let t = 1 + Double(index) / 60
            let d = desktop.presentation(at: t)
            host.start(until: t)
            let m = host.presentation(at: t, grid: grid, still: false) { Double($0.midX) }
            reference.start(until: t)
            let plain = reference.frame(at: t, grid: nil)
            let shown = reference.flexed(plain, at: t, grid: nil)
            XCTAssertEqual(d.frame, shown)
            XCTAssertEqual(m.frame, shown)
            XCTAssertEqual(m.size, plain.size)
            XCTAssertEqual(d.optics, reference.optics(at: t, grid: nil))
            XCTAssertEqual(m.lift, reference.progress(at: t, grid: nil))
            XCTAssertEqual(d.moves, !reference.isSettled(at: t))
        }
        XCTAssertEqual(source.frame(at: 4, grid: nil), rest)
        XCTAssertFalse(source.isSettled(at: 4))
    }

    func testEveryPartFollowsTheSpringOfTheMove() {
        let moved = lifted.offsetBy(dx: 60, dy: 0)
        for (goal, progress, spring) in [(lifted, 1.0, MetalGlassSpring.lift), (moved, 1, .move)] {
            var springs = LoomGlassLensSprings()
            springs.place(rest, progress: 0)
            var expected = (numbers(rest) + [0]).map { MetalGlassSpringValue($0) }
            springs.move(to: goal, progress: progress, receipt: 5)
            springs.startQueued(replaying: true, grid: nil, timerTime: nil)
            for (i, value) in (numbers(goal) + [progress]).enumerated() { expected[i].retarget(value, spring: spring, at: 5, quantum: MetalGlassPress.clockStep) }
            assert(springs, follow: expected, from: 5)
            springs.move(to: goal.insetBy(dx: 8, dy: 8), progress: 0, receipt: 5.1)
            springs.startQueued(replaying: true, grid: nil, timerTime: nil)
            let center = expected[0].value(at: 5.1) + expected[2].value(at: 5.1) / 2
            let next = GlassLensMotion.spring(centerDelta: center - Double(goal.midX), from: 1, to: 0)
            for (i, value) in (numbers(goal.insetBy(dx: 8, dy: 8)) + [0]).enumerated() { expected[i].retarget(value, spring: next, at: 5.1, quantum: MetalGlassPress.clockStep) }
            assert(springs, follow: expected, from: 5.1)
        }
    }

    func testMovesWaitInOrderForTheirFrames() {
        var grid = Grid(origin: 0, period: 0.01)
        grid.noteFrame(target: 0.01, timestamp: 0)
        var springs = LoomGlassLensSprings()
        springs.place(rest, progress: 0)
        springs.move(to: lifted, progress: 1, receipt: 0.012)
        springs.move(to: rest, progress: 0, receipt: 0.032)
        springs.startQueued(replaying: false, grid: grid, timerTime: 9)
        XCTAssertFalse(springs.isSettled(at: 9))
        XCTAssertEqual(springs.frame(at: 9, grid: nil), rest, "nothing starts before its frame")
        let first = grid.target(after: 0.012, frames: 0)
        grid.noteFrame(target: first, timestamp: first - grid.period)
        springs.startQueued(replaying: false, grid: grid, timerTime: 9)
        XCTAssertEqual(springs.frame(at: 9, grid: nil), lifted)
        XCTAssertFalse(springs.isSettled(at: 9), "the second move is still waiting")
        let second = grid.target(after: 0.032, frames: 0)
        grid.noteFrame(target: second, timestamp: second - grid.period)
        springs.startQueued(replaying: false, grid: grid, timerTime: 9)
        XCTAssertEqual(springs.frame(at: 9, grid: nil), rest)
        XCTAssertTrue(springs.isSettled(at: 9))
    }

    func testWithoutAGridMovesWaitForTheTimer() {
        var springs = LoomGlassLensSprings()
        springs.place(rest, progress: 0)
        springs.move(to: lifted, progress: 1, receipt: 1)
        springs.startQueued(replaying: false, grid: nil, timerTime: nil)
        XCTAssertFalse(springs.isSettled(at: 20))
        springs.startQueued(replaying: false, grid: nil, timerTime: 3)
        XCTAssertEqual(springs.frame(at: 3, grid: nil).minX, rest.minX, accuracy: 0.5)
        XCTAssertTrue(springs.isSettled(at: 20))
    }

    func testATabTapStaysLiftedAndDropsTheSizeBeforeTheOptics() {
        var springs = LoomGlassLensSprings()
        springs.followsTabs = true
        let rest = CGRect(x: 0, y: 4, width: 70, height: 40), next = rest.offsetBy(dx: 140, dy: 0)
        springs.place(rest, progress: 0)
        func start() { springs.startQueued(replaying: true, grid: nil, timerTime: nil) }
        springs.move(to: next.insetBy(dx: -8, dy: -8), progress: 1, receipt: 10)
        start()
        springs.move(to: next, progress: 0, receipt: 10.06)
        start()
        XCTAssertGreaterThan(springs.progress(at: 10.21, grid: nil), 0.9)
        XCTAssertEqual(springs.optics(at: 10.4, grid: nil), 0.4, accuracy: 0.4)
        XCTAssertGreaterThan(springs.optics(at: 10.4, grid: nil), springs.progress(at: 10.4, grid: nil) + 0.05)
        XCTAssertEqual(springs.frame(at: 12, grid: nil).midX, next.midX, accuracy: 0.01)
        XCTAssertTrue(springs.isSettled(at: 13))
    }

    func testALensWithoutAFrameGridStartsEachMoveWhenItCame() {
        var springs = LoomGlassLensSprings(followsTabs: true)
        let next = rest.offsetBy(dx: 90, dy: 0), hold = 5 + GlassLensMotion.tabHold
        springs.place(rest, progress: 0)
        springs.move(to: next.insetBy(dx: -8, dy: -8), progress: 1, receipt: 5)
        springs.move(to: next, progress: 0, receipt: 5.05)
        springs.start(until: 4.9)
        XCTAssertEqual(springs.frame(at: 4.9, grid: nil), rest)
        springs.start(until: hold - 0.01)
        XCTAssertEqual(springs.progress(at: hold - 0.01, grid: nil), 1, accuracy: 0.05)
        XCTAssertFalse(springs.isSettled(at: 20), "the drop is still waiting")
        springs.start(until: 6)
        XCTAssertLessThan(springs.progress(at: 6, grid: nil), 0.01, "the drop starts at its own time, not at the next frame")
        XCTAssertTrue(springs.isSettled(at: 9))
    }

    func testAMovingTabLensIsSquashedUntilItStops() {
        var springs = LoomGlassLensSprings(followsTabs: true)
        let rest = CGRect(x: 0, y: 4, width: 98, height: 40), next = rest.offsetBy(dx: 196, dy: 0).insetBy(dx: -8, dy: -8)
        func shown(_ time: Double) -> (plain: CGRect, shown: CGRect) {
            springs.start(until: time)
            let plain = springs.frame(at: time, grid: nil)
            return (plain, springs.flexed(plain, at: time, grid: nil))
        }
        springs.place(rest, progress: 0)
        springs.move(to: rest.insetBy(dx: -8, dy: -8), progress: 1, receipt: 0)
        springs.move(to: next, progress: 1, receipt: 0.3)
        var squashed = 0.0
        for frame in 0 ... 30 {
            let (plain, shown) = shown(0.3 + Double(frame) / 60)
            squashed = max(squashed, abs(Double(shown.width / plain.width) - 1))
        }
        XCTAssertGreaterThan(squashed, 0.02)
        XCTAssertFalse(springs.isSettled(at: 0.8))
        for frame in 31 ... 240 { _ = shown(0.3 + Double(frame) / 60) }
        XCTAssertTrue(springs.isSettled(at: 4.4))
        XCTAssertEqual(shown(4.4).shown, next)
        springs.move(to: rest, progress: 1, receipt: 4.5)
        for frame in 0 ... 6 { _ = shown(4.5 + Double(frame) / 60) }
        springs.place(rest, progress: 0)
        XCTAssertTrue(springs.isSettled(at: 4.6), "a placed lens has no shape left from its last move")
        XCTAssertEqual(shown(4.6).shown, rest)
    }
}

final class TabGroupStretchTests: XCTestCase {
    func testABarThatCanReorderStretchesOnlyUnderAGlassLensAndNeverWithoutTheOption() {
        for elastic in [false, true] {
            for asked in [false, true] {
                var state = LoomTabGroupState(elastic: elastic)
                state.hasGlassLens = asked
                state.apply(.init(.record(["reorder": .bool(true)])), .init())
                XCTAssertEqual(state.stretches, elastic && asked)
                state.apply(.init(.record(["reorder": .bool(false)])), .init())
                XCTAssertEqual(state.stretches, elastic)
            }
        }
    }

    func testBarGlowFollowsApplesLevelsForItsHeight() {
        for (height, big, little, side) in [(62.0, 0.8448, 0.2845, 93.0), (51, 0.9397, 0.294, 76.5), (27, 1, 0.3, 40.5)] {
            let glow = LoomGlassTouchPlan.barGlow(height: height)
            XCTAssertEqual(glow.bigGlowLevel, big, accuracy: 1e-4)
            XCTAssertEqual(glow.glowLevel, little, accuracy: 1e-4)
            XCTAssertEqual(glow.glowBaseSize, side)
            XCTAssertEqual(glow.glowLimit, MetalGlassPress.glowClamp)
            XCTAssertTrue(glow.glowIsWhite)
            XCTAssertEqual(glow.dragGlowDistance, 50)
        }
    }

    private func tabLens(optics: Double, progress: Double, stretch: CGSize = CGSize(width: 1, height: 1)) -> GlassTabLens {
        let size = CGSize(width: 77 + 16 * progress, height: 54 + 16 * progress)
        return GlassTabLens(rect: CGRect(x: 40, y: 10, width: size.width * stretch.width, height: size.height * stretch.height), size: size, optics: optics, progress: progress)
    }

    func testTabLensValuesMoveInStraightLines() throws {
        let scene = try XCTUnwrap(tabLens(optics: 0.6819989771, progress: 0.6819989771).scene(canvas: [402, 250], scale: 3))
        let apple = ["FaceOpacity": 0.682, "InnerRefractionAmount": -7.16099, "InnerRefractionHeight": 4.77399, "KeyFillHighlightAmount": 0.4682, "KeyFillHighlightEffectOffset": -0.45467,
                     "KeyFillHighlightSpread": 1.48754, "KeyFillHighlightSpreadSDR": 1.84464, "RingShadowBlurRadius": 2.364, "RingShadowMask": 0.318, "RingShadowOffset": 5.456,
                     "ShadowAmount": 11.93498, "MaxHeadroom": 6819.6894, "BlurDistance0": -6.81999]
        for (name, value) in apple { XCTAssertEqual(try XCTUnwrap(scene.inputs.numbers[name]), value, accuracy: 1e-3, name) }
        XCTAssertEqual(try XCTUnwrap(scene.inputs.shadowOffset)[1], 7.318, accuracy: 1e-3)
        let f = try XCTUnwrap(scene.foreground)
        for (value, apple) in [(f.aberrationAmount, 2.51263), (f.aberrationAngle, 0.32097), (f.aberrationHeight, 2.09881), (f.aberrationOffset, 26.52218), (f.edgeStart, -9.54799),
                               (f.edgeOpacityEnd, 0.318), (f.refractionHeight, 5.08802), (f.refractionOffset, -1.0494)] { XCTAssertEqual(value, apple, accuracy: 1e-3) }
        let rim = try XCTUnwrap(scene.rim)
        for (value, apple) in [(rim.diffuseAmountScale, 0.1023), (rim.diffuseHeightScale, 5.45599), (rim.diffuseSpreadScale, 0.4433), (rim.opacity, 0.682)] {
            XCTAssertEqual(value, apple, accuracy: 1e-3)
        }
    }

    func testIconsInTheTabLensBendTwiceAndTheBackdropFollowsTheSize() throws {
        let lens = tabLens(optics: 0.7184021700, progress: 0.5008874809), steps = lens.icons(canvas: [402, 250], scale: 1)
        XCTAssertEqual(steps.count, 2)
        for (step, apple) in zip(steps, [(-12.572038, 11.2), (-10.05763, 8.046104)]) {
            XCTAssertEqual(Double(step.amount), apple.0, accuracy: 1e-4)
            XCTAssertEqual(step.height, apple.1, accuracy: 1e-4)
        }
        XCTAssertEqual(steps.map { $0.scene.elements[0].gradientOvalization }, [0.5, 0])
        XCTAssertEqual(Double(try XCTUnwrap(lens.backdrop(canvas: [402, 250], scale: 1)).amount), 4.507987, accuracy: 1e-4)
        XCTAssertTrue(tabLens(optics: 0, progress: 0).icons(canvas: [402, 250], scale: 1).isEmpty)
        XCTAssertEqual(tabLens(optics: 0.125, progress: 0).iconOpacity, 0.5)
        XCTAssertEqual(tabLens(optics: 0.4, progress: 0).iconOpacity, 1)
        let rising = tabLens(optics: 0.5, progress: 0.25)
        XCTAssertEqual(rising.magnification, 1.04)
        XCTAssertEqual([rising.innerShadow.drop, rising.innerShadow.blur, rising.innerShadow.opacity], [3.5, 1.5, 0.03])
    }

    func testStretchedTabLensKeepsItsOwnValues() throws {
        let stretched = try XCTUnwrap(tabLens(optics: 1, progress: 1, stretch: CGSize(width: 0.93, height: 1.18)).scene(canvas: [402, 250], scale: 3))
        let still = try XCTUnwrap(tabLens(optics: 1, progress: 1).scene(canvas: [402, 250], scale: 3))
        XCTAssertEqual(stretched.inputs, still.inputs)
        XCTAssertEqual(stretched.elements, still.elements)
        let transform = try XCTUnwrap(stretched.shapeTransform)
        XCTAssertEqual(transform[2], 0.93, accuracy: 1e-9)
        XCTAssertEqual(transform[3], 1.18, accuracy: 1e-9)
    }

    func testTabLensSourceCoversItsSurroundingsInsideTheRoot() {
        for (x, width) in [(224.0, 896.0), (188, 960), (302, 640), (0.5, 640)] {
            let lens = CGRect(x: x, y: 161.6, width: 97, height: 72.7)
            XCTAssertEqual(MetalGlassPress.tabLensSourceSize(lens: lens, stretch: [x, 161.6, 97.0 / 93, 72.7 / 70], canvas: [402, 250], scale: 3), CGSize(width: width, height: 640))
        }
        let outside = CGRect(x: 900, y: 0, width: 97, height: 72.7)
        XCTAssertEqual(MetalGlassPress.tabLensSourceSize(lens: outside, stretch: nil, canvas: [402, 250], scale: 3), MetalGlassPress.lensSourceSize(lens: outside, scale: 3))
    }

    func testAStretchedTabLensCapturesEverythingBehindIt() throws {
        for (width, height) in [(1.178, 0.835), (0.921, 1.19), (1, 1)] {
            let rect = CGRect(x: 100, y: 100, width: 93 * width, height: 70 * height)
            let scene = try XCTUnwrap(GlassTabLens(rect: rect, size: CGSize(width: 93, height: 70), optics: 1, progress: 1).scene(canvas: [402, 250], scale: 3))
            let plan = MetalGlassPyramidPlan(scene: scene)
            XCTAssertLessThanOrEqual(Double(plan.capOriginCanvas[0]), rect.minX * 3)
            XCTAssertLessThanOrEqual(Double(plan.capOriginCanvas[1]), rect.minY * 3)
            XCTAssertGreaterThanOrEqual(Double(plan.capOriginCanvas[0] + plan.capSize[0]), rect.maxX * 3)
            XCTAssertGreaterThanOrEqual(Double(plan.capOriginCanvas[1] + plan.capSize[1]), rect.maxY * 3)
        }
    }

    func testAStretchedTabLensReadsAStretchedMargin() {
        let wide = CGRect(x: 152.8, y: 168.9, width: 109.1, height: 58.1), tall = CGRect(x: 71, y: 156.4, width: 85.6, height: 83.3)
        XCTAssertEqual(MetalGlassPress.tabLensSourceSize(lens: wide, stretch: [152.8, 168.9, 1.178, 0.835], canvas: [402, 250], scale: 3), CGSize(width: 1088, height: 512))
        XCTAssertEqual(MetalGlassPress.tabLensSourceSize(lens: tall, stretch: [71, 156.4, 0.921, 1.19], canvas: [402, 250], scale: 3), CGSize(width: 768, height: 640))
    }

    func testBarGlowSpotIsWhiteAndAControlKeepsItsTint() throws {
        let frame = CGRect(x: 0, y: 0, width: 360, height: 62)
        for white in [true, false] {
            var state = MetalGlassPress.State(scale: 1, glowCenter: CGPoint(x: 180, y: 31), glowSize: 93, glowOpacity: 0.28, bigGlowOpacity: 0.84, active: true)
            state.glowIsWhite = white
            let spot = try XCTUnwrap(MetalGlassVibrant.glows(state, shape: frame, map: { $0 }, scale: 1, radius: 31, dark: true).last)
            XCTAssertEqual(spot.matrix, white ? MetalGlassPress.whiteGlowMatrix : MetalGlassPress.littleGlowMatrixDark)
        }
    }
}
