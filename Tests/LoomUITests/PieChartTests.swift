import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

#if !LOOM_NO_SWIFT_ENGINE
final class PieChartTests: XCTestCase {
    let source = """
    state items = [["id": 1, "count": 60, "color": "#3478F6"], ["id": 2, "count": 30, "color": "#FF9500"], ["id": 3, "count": 10, "color": "#34C759"], ["id": 4, "count": 0, "color": "#FF2D55"]]
    state picked = ""
    ZStack { PieChart(items, text: "1.2 GB").borderColor(.background).lineWidth(1).color(.text).tint(.white).frame(width: 300, height: 200).id("c").onChange { picked = newValue } }
    """

    override func setUp() {
        super.setUp()
        PieChartLayer.reduceMotion = { true }
    }

    override func tearDown() {
        PieChartLayer.reduceMotion = { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }
        super.tearDown()
    }

    func view(_ text: String? = nil) throws -> LoomView {
        let doc = try Document(data: LoomCompiler.compile(text ?? source).encoded())
        var theme = LoomTheme.light
        let particle = CGContext(data: nil, width: 8, height: 8, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue)!.makeImage()!
        theme.images = { $0 == "spark" ? particle : nil }
        let view = LoomView(document: doc, context: LoomUIContext(theme: theme, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 300, height: 200))
        view.updateNow()
        return view
    }

    func layer(_ v: LoomView) throws -> PieChartLayer {
        try XCTUnwrap(v.element(id: "c")?.renderObject as? PieChartLayer)
    }

    func testSectionsFollowTheVisibleItems() throws {
        let v = try view()
        let l = try layer(v)
        XCTAssertEqual(l.state.model.items.map { $0.id }, ["1", "2", "3", "4"])
        XCTAssertEqual(l.state.model.text, "1.2 GB")
        let chart = try XCTUnwrap(l.sublayers?.first)
        XCTAssertEqual(chart.sublayers?.count, 3)
        let section = try XCTUnwrap(chart.sublayers?.first as? PieChartLayer.Section)
        XCTAssertEqual(section.frame, CGRect(x: 50, y: 0, width: 200, height: 200))
        XCTAssertEqual(section.gradient.type, .radial)
        XCTAssertEqual(section.gradient.locations, [0.5, 0.65, 0.75, 0.85, 1])
        let colors = try XCTUnwrap(section.gradient.colors as? [CGColor])
        XCTAssertEqual(colors.map { $0 == colors[0] }, [true, false, false, false, true])
        XCTAssertTrue(section.mask === section.shape)
        XCTAssertNotNil(section.label.contents)
        v.runtime.set("items", .list([.record(["id": .int(1), "count": .int(5), "color": .string("#3478F6")])]))
        v.updateNow()
        XCTAssertEqual(chart.sublayers?.count, 1)
        XCTAssertTrue(try XCTUnwrap(chart.sublayers?.first as? PieChartLayer.Section).label.isHidden)
    }

    func testHoverShrinksTheOtherSectionsOnLegacySteps() throws {
        let v = try view()
        let l = try layer(v)
        let blue = CGPoint(x: 150 - 70, y: 100)
        for outside in [CGPoint(x: 150, y: 100), CGPoint(x: 1, y: 1)] {
            l.hover(outside)
            XCTAssertNil(l.state.hovered)
        }
        l.hover(blue)
        XCTAssertEqual(l.state.hovered, "1")
        XCTAssertTrue(l.isTicking)
        let chart = try XCTUnwrap(l.sublayers?.first)
        let sections = try XCTUnwrap(chart.sublayers as? [PieChartLayer.Section])
        let now = l.convertTime(CACurrentMediaTime(), from: nil)
        XCTAssertEqual(sections[1].state.outline?.sector.radius, 91)
        l.tick(at: now + 8.0 / 120)
        XCTAssertEqual(sections[0].state.outline?.sector.radius, 91)
        XCTAssertEqual(sections[1].state.outline?.sector.radius ?? 0, 91 - 5 * 0.064 * 8, accuracy: 0.0001)
        l.tick(at: now + 1)
        XCTAssertEqual(sections[1].state.outline?.sector.radius ?? 0, 86, accuracy: 0.0001)
        XCTAssertFalse(l.isTicking)
        XCTAssertTrue((sections[1].shape.animationKeys() ?? []).isEmpty)
        l.hover(nil)
        XCTAssertNil(l.state.hovered)
        l.tick(at: now + 2)
        XCTAssertEqual(sections[1].state.outline?.sector.radius, 91)
        XCTAssertFalse(l.isTicking)
    }

    func testAPieOutOfSightLandsItsHoverAtOnceAndDrawsACountUpOnlyAtItsEnd() throws {
        let v = try view()
        let l = try layer(v)
        let sections = try XCTUnwrap(l.sublayers?.first?.sublayers as? [PieChartLayer.Section])
        l.frame.origin.x = 10_000
        XCTAssertFalse(l.isOnScreen)
        l.hover(CGPoint(x: 80, y: 100))
        XCTAssertEqual(sections[1].state.outline?.sector.radius ?? 0, 86, accuracy: 0.0001)
        XCTAssertFalse(l.isTicking)
        PieChartLayer.reduceMotion = { false }
        v.runtime.set("items", .list([.record(["id": .int(1), "count": .int(30), "color": .string("#3478F6")]), .record(["id": .int(2), "count": .int(30), "color": .string("#FF9500")])]))
        v.updateNow()
        l.frame.origin.x = 10_000
        XCTAssertTrue(l.isTicking)
        let now = l.convertTime(CACurrentMediaTime(), from: nil), shown = sections[0].state.outline
        l.tick(at: now + 0.2)
        XCTAssertEqual(sections[0].state.outline, shown)
        XCTAssertNotEqual(l.state.sectors.first, shown?.sector)
        l.tick(at: now + 10)
        XCTAssertEqual(sections[0].state.outline?.sector, l.state.sectors.first)
        XCTAssertFalse(l.isTicking)
    }

    func testALayerThatIsNotInAViewYetTicksOnceItIsThere() throws {
        let v = try view()
        let l = try layer(v)
        let host = try XCTUnwrap(l.superlayer)
        l.removeFromSuperlayer()
        l.hover(CGPoint(x: 80, y: 100))
        XCTAssertTrue(l.state.isMoving(at: l.convertTime(CACurrentMediaTime(), from: nil)))
        XCTAssertFalse(l.isTicking)
        host.addSublayer(l)
        awaitMain()
        XCTAssertTrue(l.isTicking)
    }

    func testADetachedPieWithAStoppedClockFinishesAfterOneRetry() throws {
        let v = try view()
        let l = try layer(v)
        l.removeFromSuperlayer()
        l.speed = 0
        l.hover(CGPoint(x: 80, y: 100))
        let now = l.convertTime(CACurrentMediaTime(), from: nil)
        XCTAssertTrue(l.state.isMoving(at: now))
        awaitMain()
        XCTAssertFalse(l.state.isMoving(at: now))
        XCTAssertFalse(l.isTicking)
    }

    func testLabelsShowExactWholePercentages() throws {
        let v = try view()
        let l = try layer(v)
        v.runtime.set("items", .list([.record(["id": .int(1), "count": .int(29), "color": .string("#3478F6")]), .record(["id": .int(2), "count": .int(71), "color": .string("#FF9500")])]))
        v.updateNow()
        let chart = try XCTUnwrap(l.sublayers?.first)
        let sections = try XCTUnwrap(chart.sublayers as? [PieChartLayer.Section])
        XCTAssertEqual(sections.compactMap { $0.state.label?.text }, ["29%", "71%"])
    }

    func testHugeCountsDoNotOverflowTheTotal() throws {
        let v = try view()
        let l = try layer(v)
        v.runtime.set("items", .list([.record(["id": .int(1), "count": .double(1e19), "color": .string("#3478F6")]), .record(["id": .int(2), "count": .double(1e19), "color": .string("#FF9500")])]))
        v.updateNow()
        let chart = try XCTUnwrap(l.sublayers?.first)
        let sections = try XCTUnwrap(chart.sublayers as? [PieChartLayer.Section])
        XCTAssertEqual(sections.compactMap { $0.state.label?.text }, ["50%", "50%"])
        l.hover(CGPoint(x: 80, y: 100))
        XCTAssertEqual(l.state.hovered, "1")
        l.hover(CGPoint(x: 220, y: 100))
        XCTAssertEqual(l.state.hovered, "2")
    }

    func testCountUpSurvivesHugeAndNegativeCounts() throws {
        PieChartLayer.reduceMotion = { false }
        let v = try view("""
        state items = [["id": 1, "count": -10000000000000000000.0, "color": "#3478F6"], ["id": 2, "count": 10000000000000000000.0, "color": "#FF9500"], ["id": 3, "count": 10000000000000000000.0, "color": "#34C759"]]
        ZStack { PieChart(items, text: "1 KB").frame(width: 300, height: 200).id("c") }
        """)
        let l = try layer(v)
        v.runtime.set("items", .list([.record(["id": .int(1), "count": .double(1e19), "color": .string("#3478F6")])]))
        v.updateNow()
        l.tick(at: l.convertTime(CACurrentMediaTime(), from: nil) + 10)
        XCTAssertFalse(l.isTicking)
        XCTAssertEqual(l.state.sectors.map(\.count), [9_200_000_000_000_000_000])
        XCTAssertEqual(l.state.model.items.map { $0.count }, [9_200_000_000_000_000_000])
    }

    func testClickReportsTheItemUnderThePointer() throws {
        let v = try view()
        let l = try layer(v)
        XCTAssertEqual(l.click(at: CGPoint(x: 150 + 70, y: 100)), "2")
        XCTAssertEqual(l.click(at: CGPoint(x: 150, y: 100)), nil)
    }

    func testCentreTextShrinksToTheInnerCircle() throws {
        let small = PieChartText.counter("1.2 GB", limit: 80)
        XCTAssertLessThanOrEqual(small.size.width, 80)
        XCTAssertEqual(small.cells.count, 6)
        let long = PieChartText.counter("Nothing to show here at all", limit: 80)
        XCTAssertLessThanOrEqual(long.size.width, 80)
        XCTAssertLessThan(long.size.height, small.size.height)
        let v = try view("""
        state total = "1 KB"
        ZStack { PieChart([["id": 1, "count": 1, "color": "#3478F6"]], text: total).frame(width: 300, height: 200).id("c") }
        """)
        let l = try layer(v), first = l.total.frame
        v.runtime.set("total", .string("1,234.5 GB"))
        v.updateNow()
        XCTAssertGreaterThan(l.total.frame.width, first.width)
        XCTAssertEqual(l.total.frame, l.state.layout.totalFrame(l.total.frame.size))
    }

    func testCountUpStepsAtSixtyHertzAndStops() throws {
        PieChartLayer.reduceMotion = { false }
        let v = try view()
        let l = try layer(v)
        XCTAssertTrue(l.isTicking)
        XCTAssertEqual(l.state.sectors.count, 4)
        let first = l.state.sectors[0].count
        XCTAssertGreaterThan(first, 25)
        XCTAssertLessThan(first, 60)
        let now = l.convertTime(CACurrentMediaTime(), from: nil)
        l.tick(at: now + 10.0 / 60)
        XCTAssertGreaterThan(l.state.sectors[0].count, first)
        l.tick(at: now + 10)
        XCTAssertEqual(l.state.sectors.map(\.count), [60, 30, 10])
        XCTAssertFalse(l.isTicking)
        v.runtime.set("items", .list([
            .record(["id": .int(1), "count": .int(10), "color": .string("#3478F6"), "badge": .list([.record(["text": .string("First")])])]),
            .record(["id": .int(2), "count": .int(30), "color": .string("#FF9500"), "badge": .list([.record(["text": .string("Second")])])])
        ]))
        v.updateNow()
        XCTAssertEqual(l.state.sectors.map(\.count), [59, 30])
        let left = CGPoint(x: 80, y: 100)
        XCTAssertEqual(l.click(at: left), "1")
        l.hover(left)
        XCTAssertEqual(l.state.hovered, "1")
        let start = try XCTUnwrap(l.tooltip).position
        XCTAssertEqual(start, l.state.bubble?.origin)
        XCTAssertLessThan(start.x, 100)
        l.tick(at: now + 20)
        XCTAssertEqual(l.state.hovered, "2")
        XCTAssertEqual(l.tooltip?.position, l.state.bubble?.origin)
        XCTAssertNotEqual(l.tooltip?.position, start)
        XCTAssertEqual(l.click(at: left), "2")
        XCTAssertNil(l.tooltip)
        l.hover(CGPoint(x: 81, y: 100))
        XCTAssertNotNil(l.tooltip)
    }

    func testStationaryPointerFollowsTheVisibleSliceWithReducedMotion() throws {
        let v = try view()
        let l = try layer(v)
        l.hover(CGPoint(x: 80, y: 100))
        XCTAssertEqual(l.state.hovered, "1")
        v.runtime.set("items", .list([
            .record(["id": .int(1), "count": .int(10), "color": .string("#3478F6")]),
            .record(["id": .int(2), "count": .int(30), "color": .string("#FF9500"), "badge": .string("Second")])
        ]))
        v.updateNow()
        XCTAssertEqual(l.state.hovered, "2")
        XCTAssertNil(try XCTUnwrap(l.tooltip).animation(forKey: "opacity"))
    }

    func testTooltipShowsTheHoveredBadgeAndFades() throws {
        let v = try view("""
        state items = [["id": 1, "count": 60, "color": "#3478F6", "badge": [["text": "60%", "weight": "medium"], ["text": "  Videos"]]], ["id": 2, "count": 40, "color": "#FF9500"]]
        ZStack { PieChart(items, text: "1 KB").frame(width: 300, height: 200).id("c") }
        """)
        let l = try layer(v)
        l.hover(CGPoint(x: 80, y: 100))
        let tip = try XCTUnwrap(l.tooltip)
        XCTAssertNotNil(tip.text.contents)
        let enter = try XCTUnwrap(tip.animation(forKey: "opacity") as? CABasicAnimation)
        XCTAssertEqual(enter.duration, 0.2)
        XCTAssertEqual(enter.fromValue as? Double, 0)
        XCTAssertEqual(enter.toValue as? Double, 1)
        XCTAssertEqual(tip.cornerCurve, .continuous)
        l.hover(CGPoint(x: 220, y: 100))
        XCTAssertNil(l.tooltip)
        XCTAssertEqual(tip.opacity, 0)
        let leave = try XCTUnwrap(tip.animation(forKey: "opacity") as? CABasicAnimation)
        XCTAssertEqual(leave.fromValue as? Double, l.state.leaving?.opacity(at: 0))
        XCTAssertEqual(leave.toValue as? Double, 0)
        XCTAssertNil(l.click(at: CGPoint(x: 150, y: 100)))
    }

    func testParticlesRunOnCoreAnimationUnderTheSectionMask() throws {
        PieChartLayer.reduceMotion = { false }
        let v = try view("""
        state items = [["id": 1, "count": 60, "color": "#3478F6", "particle": "spark"], ["id": 2, "count": 40, "color": "#FF9500"]]
        ZStack { PieChart(items, text: "1 KB").frame(width: 300, height: 200).id("c") }
        """)
        let l = try layer(v)
        let chart = try XCTUnwrap(l.sublayers?.first)
        let sections = try XCTUnwrap(chart.sublayers as? [PieChartLayer.Section])
        let withParticles = try XCTUnwrap(sections.first { $0.particleBox != nil })
        let box = try XCTUnwrap(withParticles.particleBox)
        XCTAssertEqual(box.sublayers?.count, 3)
        XCTAssertEqual((box as? CAReplicatorLayer)?.instanceCount, 8)
        XCTAssertEqual(withParticles.sublayers?.firstIndex(of: box), 1)
        let particle = try XCTUnwrap(box.sublayers?.first)
        XCTAssertEqual(particle.bounds.size, CGSize(width: 4, height: 4))
        let cycle = try XCTUnwrap(particle.animation(forKey: "cycle") as? CAKeyframeAnimation)
        XCTAssertEqual(cycle.repeatCount, .infinity)
        XCTAssertEqual(cycle.values?.count, PieChartParticles.lives * 2)
        for track in PieChartParticles.tracks {
            for life in track.cycle {
                XCTAssertTrue((20 ..< 40).contains(life.velocity))
                XCTAssertTrue((0.1 ..< 0.4).contains(life.alpha))
                XCTAssertTrue((0.11 ... 0.22).contains(life.scale))
            }
        }
        XCTAssertEqual(sections.filter { $0.particleBox != nil }.count, 1)
        l.particlesFrozen = true
        XCTAssertEqual(box.speed, 0)
        l.particlesFrozen = false
        XCTAssertEqual(box.speed, 1)
    }
}
#endif
