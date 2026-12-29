@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
import XCTest

final class ChartMotionTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 400, height: 340) }
    private var now = 0.0
    override func setUp() { super.setUp(); prepareDesktopText() }

    private func open(_ type: String = "line", chart: String = "", bound: Bool = true, names: [String] = ["Joined", "Left"]) throws -> Screen {
        let days = (0..<11).map { "\(1_704_067_200 + $0 * 86_400).0" }.joined(separator: ", ")
        let series = names.enumerated().map { i, name in
            let values = (0..<11).map { "\((i == 0 ? 100 : 10) * ($0 + 1)).0" }.joined(separator: ", ")
            return "[\"id\": \"y\(i)\", \"name\": \"\(name)\", \"color\": \"#34C759\", \"values\": [\(values)]]"
        }
        let screen = try make("""
        state days = [\(days)]
        state series = [\(series.joined(separator: ", "))]
        state range = [0.0, 1.0]
        state visible = [\(names.indices.map { "\"y\($0)\"" }.joined(separator: ", "))]
        on narrow() { range = [0.0, 0.5] }
        on widen() { range = [0.0, 1.0] }
        on trim() { range = [0.0, 0.99995] }
        on raise() { series[1].values = [90.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0, 90.0, 100.0, 110.0] }
        VStack(spacing: 0) {
            Chart(type: .\(type), series: series, x: days\(bound ? ", range: $range, visible: $visible" : "")\(chart)).height(250).fillWidth()
            ChartPreview(type: .\(type), series: series, x: days\(bound ? ", range: $range, visible: $visible" : "")).height(48).fillWidth()
            ChartLegend(series: series\(bound ? ", visible: $visible" : "")).fillWidth()
        }
        """, held: true)
        now = 0
        screen.frame(size, scale: 2, time: 0)
        return screen
    }

    private func run(_ screen: Screen, frames: Int) {
        for _ in 0..<frames { now += 1.0 / 60; screen.frame(size, scale: 2, time: now) }
    }

    typealias Plot = (isMoving: Bool, isPie: Bool, area: CGRect, target: ClosedRange<Double>, range: ClosedRange<Double>, left: ClosedRange<Double>, right: ClosedRange<Double>?, weights: [Double], piePop: [Double], leftTicks: [String], rightTicks: [String], paths: [[Double]], angles: [Double], tooltip: CGRect?)
    private func plot(_ screen: Screen, after frames: Int = 0) throws -> Plot {
        run(screen, frames: frames)
        return try Self.shown(screen)
    }

    static func shown(_ screen: Screen) throws -> Plot {
        var r = try XCTUnwrap(screen.hostedPage?.observe([.string("chart"), .int(0)]))
        func range() throws -> ClosedRange<Double> { try XCTUnwrap(r.double())...XCTUnwrap(r.double()) }
        func numbers() throws -> [Double] { try XCTUnwrap(r.items { $0.double() }) }
        let moves = try XCTUnwrap(r.byte()), pie = try XCTUnwrap(r.byte()), area = try XCTUnwrap(r.rect())
        let target = try range(), shown = try range(), left = try range(), right = try XCTUnwrap(r.byte()) == 1 ? try range() : nil
        let weights = try numbers(), pops = try numbers(), ticks = try XCTUnwrap(r.items { $0.text() }), other = try XCTUnwrap(r.items { $0.text() })
        let paths = try (0..<XCTUnwrap(r.count())).map { _ in try numbers() }
        return try (moves != 0, pie != 0, area, target, shown, left, right, weights, pops, ticks, other, paths, numbers(), r.rect())
    }

    private func legend(_ screen: Screen, at time: Double? = nil) throws -> (isShaking: Bool, frames: [CGRect], shifts: [Double], visibleMask: [Bool]) {
        var r = try XCTUnwrap(screen.hostedPage?.observe([.string("chartLegend"), .int(0), .double(time ?? now)]))
        let shakes = try XCTUnwrap(r.byte()), chips = try (0..<XCTUnwrap(r.count())).map { _ in try (XCTUnwrap(r.rect()), XCTUnwrap(r.double()), XCTUnwrap(r.byte()) == 1) }
        return (shakes != 0, chips.map(\.0), chips.map(\.1), chips.map(\.2))
    }

    private func tapChip(_ screen: Screen, _ index: Int) throws {
        let frame = try XCTUnwrap(legend(screen).frames.dropFirst(index).first)
        screen.click(CGPoint(x: frame.midX, y: 298 + frame.midY))
    }

    func testAChangedRangeSlidesToItsNewEnd() throws {
        let screen = try open()
        _ = screen.runtime.handle("narrow", [])
        XCTAssertEqual(try plot(screen, after: 1).range, 0...1)
        let middle = try plot(screen, after: 3).range.upperBound
        XCTAssertGreaterThan(middle, 0.5)
        XCTAssertLessThan(middle, 1)
        XCTAssertEqual(middle, 0.7032848298702995, accuracy: 1e-12)
        XCTAssertEqual(try plot(screen).left.upperBound, 1054.9272448054494, accuracy: 1e-10)
        XCTAssertEqual(try plot(screen).target, 0...0.5)
        XCTAssertEqual(try plot(screen, after: 60).range, 0...0.5)
        XCTAssertFalse(try plot(screen).isMoving)
    }

    func testARangeChangeBelowTheAnimationThresholdStillReachesItsTarget() throws {
        let screen = try open()
        _ = screen.runtime.handle("trim", [])
        XCTAssertEqual(try plot(screen, after: 1).range, 0...0.99995)
        XCTAssertFalse(try plot(screen).isMoving)
    }

    func testRetargetingStartsFromTheDisplayedRangeAndReducedMotionFinishesIt() throws {
        hold(LoomStandardLibrary.reduceMotionOverride, false) { LoomStandardLibrary.reduceMotionOverride = $0 }
        let screen = try open()
        _ = screen.runtime.handle("narrow", [])
        let middle = try plot(screen, after: 4).range.upperBound
        XCTAssertGreaterThan(middle, 0.5)
        XCTAssertLessThan(middle, 1)
        _ = screen.runtime.handle("widen", [])
        let returning = try plot(screen, after: 1).range.upperBound
        XCTAssertGreaterThan(returning, middle)
        XCTAssertLessThan(returning, 1)
        LoomStandardLibrary.reduceMotionOverride = true
        XCTAssertEqual(try plot(screen, after: 1).range, 0...1)
        XCTAssertFalse(try plot(screen).isMoving)
    }

    func testChangingOnlyTheRightAxisReplotsTheSecondSeries() throws {
        func screen(dual: Bool) throws -> Screen {
            let screen = try make("""
            state dual = \(dual)
            state series = [
                ["id": "a", "name": "A", "color": "#34C759", "values": [0.0, 500.0, 1000.0]],
                ["id": "b", "name": "B", "color": "#FF3B30", "values": [0.0, 100.0, 50.0]]
            ]
            on flip() { dual = !dual }
            VStack { Chart(type: .line, series: series, x: [1.0, 2.0, 3.0], dualAxis: dual).height(250).fillWidth() }
            """, held: true)
            screen.frame(size, scale: 2, time: 0)
            return screen
        }
        for dual in [false, true] {
            let current = try screen(dual: dual)
            let before = try plot(current), expected = try plot(screen(dual: !dual))
            XCTAssertEqual(before.left, expected.left)
            XCTAssertNotEqual(before.right, expected.right)
            XCTAssertNotEqual(before.paths.last, expected.paths.last)
            _ = current.runtime.handle("flip", [])
            let changed = try plot(current, after: 1)
            XCTAssertEqual(changed.rightTicks, expected.rightTicks)
            XCTAssertEqual(changed.right, expected.right)
            XCTAssertEqual(changed.paths, expected.paths)
            XCTAssertFalse(try plot(current).isMoving)
        }
    }

    func testAHiddenSeriesFadesWhileTheScaleMoves() throws {
        let screen = try open(), before = try plot(screen)
        try tapChip(screen, 0)
        let middle = try plot(screen, after: 4)
        XCTAssertGreaterThan(middle.weights[0], 0)
        XCTAssertLessThan(middle.weights[0], 1)
        XCTAssertEqual(middle.weights[0], 0.40656965974059917, accuracy: 1e-12)
        XCTAssertEqual(middle.left.upperBound, 684.0332821433237, accuracy: 1e-10)
        XCTAssertEqual(middle.weights[1], 1)
        XCTAssertLessThan(middle.left.upperBound, before.left.upperBound)
        XCTAssertNotEqual(middle.leftTicks, before.leftTicks)
        let after = try plot(screen, after: 90)
        XCTAssertEqual(after.weights, [0, 1])
        XCTAssertLessThan(after.left.upperBound, middle.left.upperBound)
        XCTAssertLessThan(after.left.upperBound, 200)
    }

    func testDraggingThePreviewFollowsThePointerAtOnce() throws {
        for bound in [true, false] {
            let screen = try open(bound: bound)
            screen.down(CGPoint(x: 384, y: 274), button: 0, clicks: 1, modifiers: 0)
            screen.move(CGPoint(x: 200, y: 274), held: true)
            let dragged = try plot(screen, after: 1)
            XCTAssertEqual(dragged.range, 0...0.5)
            XCTAssertFalse(try plot(screen).isMoving)
            screen.up(CGPoint(x: 200, y: 274), button: 0, clicks: 1, modifiers: 0)
            XCTAssertEqual(try plot(screen, after: 30).left, dragged.left)
        }
    }

    func testAHoveredPieSliceMovesOutAndBack() throws {
        let screen = try open("pie")
        let initial = try plot(screen)
        XCTAssertEqual(try plot(screen).piePop, [0, 0])
        let angle = try XCTUnwrap(initial.angles.first), area = initial.area
        let point = CGPoint(x: area.midX + cos(angle) * 30, y: area.midY + sin(angle) * 30)
        screen.move(point, held: false)
        XCTAssertGreaterThan(try plot(screen, after: 4).piePop[0], 0)
        XCTAssertLessThan(try plot(screen).piePop[0], 1)
        XCTAssertEqual(try plot(screen, after: 60).piePop, [1, 0])
        XCTAssertFalse(try plot(screen).isMoving)
        screen.move(CGPoint(x: 2, y: 338), held: false)
        XCTAssertGreaterThan(try plot(screen, after: 4).piePop[0], 0)
        XCTAssertEqual(try plot(screen, after: 60).piePop, [0, 0])
    }

    func testTheTooltipStandsOnDevicePixels() throws {
        for (scale, x) in [(1, 60), (1.25, 60.8), (1.5, 91 / 1.5), (2, 60.5)] {
            let screen = try open()
            screen.move(CGPoint(x: 53, y: 120), held: false)
            screen.frame(size, scale: scale, time: 1)
            XCTAssertEqual(try XCTUnwrap(plot(screen).tooltip).minX, x, accuracy: 1e-9)
        }
    }

    func testAPointerAtRestGetsItsTooltipAgainWhenAPieOpensOrTheRangeChanges() throws {
        for (type, extra, change) in [("line", "", "raise"), ("percent", ", zoomToPie: true", "")] {
            let screen = try open(type, chart: extra), point = CGPoint(x: 240, y: 150)
            screen.move(point, held: false)
            XCTAssertNotNil(try plot(screen, after: 1).tooltip)
            if change.isEmpty {
                screen.click(point)
                XCTAssertTrue(try plot(screen).isPie)
            } else {
                _ = screen.runtime.handle(change, [])
            }
            XCTAssertNotNil(try plot(screen, after: 40).tooltip, type)
        }
    }

    func testAPointerThatCameWhileTheChartLoadedGetsItsTooltipWhenItIsReady() throws {
        let screen = try open(chart: ", loading: range[1] < 1")
        _ = screen.runtime.handle("narrow", [])
        run(screen, frames: 1)
        screen.move(CGPoint(x: 240, y: 150), held: false)
        run(screen, frames: 1)
        _ = screen.runtime.handle("widen", [])
        XCTAssertNotNil(try plot(screen, after: 30).tooltip)
    }

    func testTheTooltipNamesTheDayUnderARestingPointerWhileTheRangeMoves() throws {
        let screen = try open(), area = try plot(screen).area, pointer = CGPoint(x: 126.4, y: 120)
        func expectTheTooltip(within distance: CGFloat, of x: CGFloat, line: UInt = #line) throws {
            let box = try XCTUnwrap(plot(screen).tooltip)
            XCTAssertLessThan(min(abs(box.minX - 8 - x), abs(box.maxX + 8 - x)), distance, "\(box) \(x)", line: line)
        }
        screen.move(pointer, held: false)
        run(screen, frames: 1)
        try expectTheTooltip(within: 1, of: area.minX + 0.3 * area.width)
        _ = screen.runtime.handle("narrow", [])
        for _ in 0..<90 {
            let range = try plot(screen, after: 1).range, day = 0.1 * area.width / (range.upperBound - range.lowerBound)
            try expectTheTooltip(within: day / 2 + 1, of: pointer.x)
        }
        XCTAssertEqual(try plot(screen).range, 0...0.5)
        try expectTheTooltip(within: 1, of: area.minX + 0.2 * area.width)
    }

    func testTheLastVisibleSeriesShakesItsChip() throws {
        let screen = try open()
        try tapChip(screen, 0)
        run(screen, frames: 60)
        XCTAssertEqual(try legend(screen, at: now).shifts[1], 0)
        try tapChip(screen, 1)
        XCTAssertEqual(try legend(screen).visibleMask, [false, true])
        run(screen, frames: 1)
        let start = now
        XCTAssertEqual(try legend(screen, at: start).shifts[1], 0)
        XCTAssertEqual(try legend(screen, at: start + 0.28 / 6).shifts[1], -5, accuracy: 1e-6)
        XCTAssertEqual(try legend(screen, at: start + 0.28 / 4).shifts[1], 0, accuracy: 1e-6)
        XCTAssertEqual(try legend(screen, at: start + 0.28 / 3).shifts[1], 5, accuracy: 1e-6)
        XCTAssertEqual(try legend(screen, at: start + 0.28 / 3).shifts[0], 0)
        run(screen, frames: 20)
        XCTAssertFalse(try legend(screen).isShaking)
    }

    func testChartsJumpWithReducedMotionOrWithoutAnimation() throws {
        let known = LoomStandardLibrary.reduceMotionOverride
        defer { LoomStandardLibrary.reduceMotionOverride = known }
        for reduced in [true, false] {
            LoomStandardLibrary.reduceMotionOverride = reduced
            let screen = try open(chart: reduced ? "" : ", animated: false")
            _ = screen.runtime.handle("narrow", [])
            XCTAssertEqual(try plot(screen, after: 1).range, 0...0.5)
            try tapChip(screen, 0)
            XCTAssertEqual(try plot(screen, after: 1).weights, [0, 1])
            XCTAssertFalse(try self.plot(screen).isMoving)
        }
    }

    func testChangedValuesAreDrawnWithinTheSameScale() throws {
        let screen = try open(), before = try plot(screen).paths
        _ = screen.runtime.handle("raise", [])
        XCTAssertNotEqual(try plot(screen, after: 1).paths, before)
        XCTAssertFalse(try plot(screen).isMoving)
    }

    func testALegendWithOneSeriesHasNoChips() throws {
        let screen = try open(names: ["Joined"])
        XCTAssertEqual(try legend(screen).frames, [])
    }

    func testAChartWithAnErrorKeepsTheHeightOfItsCard() throws {
        let screen = try make("""
        VStack { Chart(type: .line, series: [], x: [], error: "No data").fillWidth() }
        """, held: true)
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(try XCTUnwrap(screen.runtime.root.first(.chart)).frame.height, 338)
    }
}

private extension Element {
    func first(_ kind: NodeKind) -> Element? { self.kind == kind ? self : children.lazy.compactMap { $0.first(kind) }.first }
}
