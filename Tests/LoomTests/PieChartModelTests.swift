import XCTest
@testable import LoomCore

final class PieChartModelTests: XCTestCase {
    typealias Model = PieChartModel<Int, String, Int>

    func testCountsStartAtMeanAndRetargetFromShownValue() {
        let model = Model(items: [.init(id: "a", count: 10, color: 1), .init(id: "b", count: 30, color: 2)])
        var counts = model.counts(from: Model(), counting: [:])
        XCTAssertEqual(model.shown(model.items[0], counting: counts), 20)
        model.stepCount(&counts)
        XCTAssertEqual(counts["a"]?.value, 19)
        XCTAssertEqual(counts["b"]?.value, 21)
        let next = Model(items: [.init(id: "b", count: 20, color: 2)])
        counts = next.counts(from: model, counting: counts)
        XCTAssertEqual(counts, ["b": Model.Count(value: 21, time: 0)])
        next.stepCount(&counts)
        next.stepCount(&counts)
        XCTAssertTrue(counts.isEmpty)
        XCTAssertEqual(next.shown(next.items[0], counting: counts), 20)
    }

    func testHitAndTooltipUseVisibleSliceInRectangularBounds() {
        let layout = PieChartLayout(size: CGSize(width: 300, height: 200), strokeWidth: 1)
        let edges: [CGFloat] = [0, .pi / 4, 3 * .pi / 4, 2 * .pi]
        let slices = (0..<3).map { PieChartSector(index: $0, count: 1, start: edges[$0], end: edges[$0 + 1], radius: 91) }
        let origin = layout.tooltipOrigin(slices[1])
        XCTAssertEqual(origin, CGPoint(x: 150, y: 172))
        XCTAssertEqual(layout.sector(at: origin, in: slices), slices[1])
        XCTAssertNil(layout.sector(at: CGPoint(x: 150, y: 100), in: slices))
        XCTAssertNil(layout.sector(at: origin, in: []))
    }

    func testAHitIsInsideTheRingAndFindsASliceThatPassesTheFullTurn() {
        let layout = PieChartLayout(size: CGSize(width: 200, height: 200), strokeWidth: 10)
        let slices = [PieChartSector(index: 0, count: 1, start: .pi, end: 2 * .pi, radius: 82), PieChartSector(index: 1, count: 1, start: 2 * .pi, end: 3 * .pi, radius: 82)]
        for y in [100, 139, 183, 199] as [CGFloat] { XCTAssertNil(layout.sector(at: CGPoint(x: 100, y: y), in: slices), "\(y)") }
        for y in [141, 160, 181] as [CGFloat] { XCTAssertEqual(layout.sector(at: CGPoint(x: 100, y: y), in: slices)?.index, 1, "\(y)") }
        XCTAssertEqual(layout.sector(at: CGPoint(x: 100, y: 40), in: slices)?.index, 0)
    }

    func testRadiusAndPercentageLabels() {
        let layout = PieChartLayout(size: CGSize(width: 300, height: 200), strokeWidth: 1)
        XCTAssertEqual(layout.radius(shrink: 1, visibleCount: 2), 86)
        let r = layout.radius(shrink: 1, visibleCount: 1)
        XCTAssertEqual(r, 91)
        let (font, point) = layout.label(0, r)
        XCTAssertEqual(font, 11)
        XCTAssertEqual(point.x, 167.228, accuracy: 0.001)
        XCTAssertEqual(point.y, 100)
        XCTAssertNil(layout.percentage(3, total: 100))
        XCTAssertEqual(layout.percentage(4, total: 100), "4%")
        XCTAssertEqual(layout.percentage(1, total: 3), "33%")
        XCTAssertNil(layout.percentage(3, total: 3))
    }

    func testSectorsAndParticleLivesHaveTheLayoutThatRustWrites() {
        typealias Sector = PieChartSector
        typealias Life = PieChartParticles.Life
        XCTAssertEqual([\Sector.index, \Sector.count, \Sector.start, \Sector.end, \Sector.radius].map { MemoryLayout<Sector>.offset(of: $0) }, [0, 8, 16, 24, 32])
        XCTAssertEqual([\Life.velocity, \Life.alpha, \Life.scale].map { MemoryLayout<Life>.offset(of: $0) }, [0, 8, 16])
        XCTAssertEqual([MemoryLayout<Sector>.stride, MemoryLayout<Life>.stride], [40, 24])
    }

    func testTheTotalSitsInTheMiddleOfTheHole() {
        XCTAssertEqual(PieChartLayout(size: CGSize(width: 100, height: 200), strokeWidth: 1).totalLimit, 40)
        XCTAssertEqual(PieChartLayout(size: CGSize(width: 100, height: 140), strokeWidth: 1).totalFrame(CGSize(width: 31, height: 19)), CGRect(x: 35, y: 61, width: 31, height: 19))
    }

    func testBothEdgesOfTheRingAreDarker() {
        XCTAssertEqual(PieChartShade.brightness, 0.96)
        XCTAssertEqual(PieChartShade.stops.map(\.place), [0.5, 0.65, 0.75, 0.85, 1])
        XCTAssertEqual(PieChartShade.stops.map(\.amount), [1, 0, 0, 0, 1])
        for (place, amount) in [(0.2, 1), (0.5, 1), (0.575, 0.5), (0.65, 0), (0.7, 0), (0.85, 0), (0.925, 0.5), (1, 1), (1.2, 1)] as [(Double, Double)] {
            XCTAssertEqual(PieChartShade.amount(at: place), amount, accuracy: 1e-9, "\(place)")
        }
    }

    func testParticleFramesSpanOneCycle() throws {
        XCTAssertEqual(PieChartParticles.tracks.count * PieChartParticles.instances, PieChartParticles.count)
        let track = try XCTUnwrap(PieChartParticles.tracks.first)
        var last = 0.0
        var frames = 0
        let duration = track.frames { life, start, end, from, to in
            XCTAssertEqual(start, CGPoint(x: 142, y: 100))
            XCTAssertEqual(end, CGPoint(x: 210, y: 100))
            XCTAssertEqual(life.duration * Double(life.velocity), 68, accuracy: 1e-8)
            XCTAssertEqual(from, last)
            XCTAssertGreaterThan(to, from)
            last = to
            frames += 1
        }
        XCTAssertEqual(frames, PieChartParticles.lives)
        XCTAssertEqual(last, 1)
        XCTAssertGreaterThan(duration, 0)
    }

    func testSectorsFollowEachOtherAndSkipEmptyItems() {
        let model = Model(items: [.init(id: "a", count: 1, color: 1), .init(id: "none", count: 0, color: 2), .init(id: "b", count: 3, color: 3)])
        let layout = PieChartLayout(size: CGSize(width: 300, height: 200), strokeWidth: 1)
        let (sectors, total) = layout.sectors(model, counting: [:]) { $0 == 2 ? 1 : 0 }
        XCTAssertEqual(total, 4)
        XCTAssertEqual(sectors.map(\.index), [0, 2])
        XCTAssertEqual(sectors.map(\.radius), [91, 86])
        XCTAssertEqual(sectors[0].start, .pi / 3)
        XCTAssertEqual(sectors[0].end, .pi / 3 + .pi / 2, accuracy: 1e-9)
        XCTAssertEqual(sectors[1].start, sectors[0].end)
        XCTAssertEqual(sectors[1].end, .pi / 3 + 2 * .pi, accuracy: 1e-9)
        XCTAssertEqual(sectors[1].middle, .pi / 3 + 1.25 * .pi, accuracy: 1e-9)
        XCTAssertEqual(layout.sectors(model, counting: ["a": Model.Count(value: 3, time: 0)]) { _ in 0 }.total, 6)
        XCTAssertTrue(layout.sectors(Model(), counting: [:]) { _ in 0 }.sectors.isEmpty)
    }

    func testTheCountUpRunsAtItsOwnRateAndLands() {
        let model = Model(items: [.init(id: "a", count: 100, color: 1), .init(id: "b", count: 300, color: 2)])
        var fast = PieChartCountUp(), slow = PieChartCountUp()
        fast.begin(model, from: Model(), at: 5)
        slow.begin(model, from: Model(), at: 5)
        XCTAssertTrue(fast.isRunning)
        XCTAssertFalse(fast.advance(model, to: 5.001))
        for frame in 1...30 { _ = fast.advance(model, to: 5 + Double(frame) / 120) }
        XCTAssertTrue(slow.advance(model, to: 5.25))
        XCTAssertEqual(fast.counts, slow.counts)
        XCTAssertEqual(fast.steps, 16)
        XCTAssertTrue(slow.advance(model, to: 60))
        XCTAssertFalse(slow.isRunning)
        XCTAssertFalse(slow.advance(model, to: 61))
    }

    func testHoverShrinksTheOthersAndContinuesFromTheShownFrame() {
        var hover = PieChartHover()
        hover.retarget(["a", "b"], selected: nil, at: 0)
        XCTAssertFalse(hover.isRunning(at: 0))
        hover.retarget(["a", "b"], selected: "a", at: 1)
        XCTAssertTrue(hover.isRunning(at: 1))
        XCTAssertEqual(hover.frames, 17)
        XCTAssertEqual(hover.shrink(1, frame: hover.frame(at: 1)), 0)
        let middle = hover.shrink(1, frame: hover.frame(at: 1.05))
        XCTAssertTrue(middle > 0 && middle < 1)
        XCTAssertEqual(hover.shrink(0, frame: hover.frame(at: 9)), 0)
        XCTAssertEqual(hover.shrink(1, frame: hover.frame(at: 9)), 1)
        var released = hover
        released.retarget(["a", "b"], selected: nil, at: 9)
        XCTAssertEqual(released.frames, 32, "the others grow back when nothing is selected any more")
        hover.retarget(["b", "c"], selected: nil, at: 1.05)
        XCTAssertEqual(hover.shrink(0, frame: 0), middle)
        XCTAssertEqual(hover.shrink(1, frame: 0), 0)
        XCTAssertEqual(hover.shrink(5, frame: 0), 0)
        hover.finish(at: 1.05)
        XCTAssertFalse(hover.isRunning(at: 1.05))
        XCTAssertEqual(hover.frame(at: 1.05), hover.frames - 1)
    }

    func testItemsReadRecordsWithDefaults() {
        let value = Value.list([.record(["id": .string("a"), "count": .double(5), "badge": .string("A"), "particle": .string("dot")]), .string("skipped"),
                                .record(["count": .double(-3), "particle": .string("")]), .record(["count": .double(.infinity)])])
        let items = Model.items(value, color: { $0 == nil ? 7 : 1 }, badge: { $0.asString }, particle: { $0.count })
        XCTAssertEqual(items, [.init(id: "a", count: 5, color: 7, badge: "A", particle: 3), .init(id: "2", count: 0, color: 7), .init(id: "3", count: 0, color: 7)])
        XCTAssertTrue(Model.items(.null, color: { _ in 0 }, badge: { _ in nil }, particle: { _ in nil }).isEmpty)
    }

    func testAParticleIsWhereItsKeyFramesPutIt() throws {
        let track = try XCTUnwrap(PieChartParticles.tracks.last)
        var time = 0.0
        for life in track.cycle {
            let start = track.at(time + 1e-6), middle = track.at(time + life.duration / 2)
            XCTAssertEqual(start.distance, 42, accuracy: 0.001)
            XCTAssertEqual(middle.distance, 76, accuracy: 0.001)
            XCTAssertEqual(middle.life.alpha, life.alpha)
            time += life.duration
        }
        XCTAssertEqual(track.at(time + 0.5).distance, track.at(0.5).distance, accuracy: 0.001)
        XCTAssertEqual(track.at(-0.5).distance, track.at(time - 0.5).distance, accuracy: 0.001)
    }

    func testStyleInitializerMapsDefaultsAndOverrides() {
        let element = Element(node: 0, kind: .pieChart, scope: .empty)
        (element.storedStyle.steps, element.storedStyle.text, element.storedStyle.lineWidth, element.storedStyle.borderColor) = (Value.list([.record(["id": .string("a"), "count": .double(4)])]), "4", 3, .token("edge"))
        let model = PieChartModel<String, String, String>(style: element.style, dark: true, particleScale: 3, color: { $0?.string ?? $1 }, badge: { $0.asString }, particle: { $0 })
        XCTAssertEqual([model.items.first?.color, model.stroke, model.textColor, model.labelColor, model.tooltipTint], ["accent", "edge", "text", "white", PieChartBubble.tint.string])
        XCTAssertEqual([model.strokeWidth, model.particleScale, model.dark ? 1 : 0], [3, 3, 1])
        let plain = PieChartModel<String, String, String>(style: Element(node: 1, kind: .pieChart, scope: .empty).style, color: { $0?.string ?? $1 }, badge: { $0.asString }, particle: { $0 })
        XCTAssertEqual(plain.stroke, "background")
        XCTAssertEqual(plain.strokeWidth, 1)
    }
}
