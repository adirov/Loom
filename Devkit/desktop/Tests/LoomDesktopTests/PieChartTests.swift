@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
import XCTest

final class PieChartTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 300, height: 200) }
    override func setUp() { super.setUp(); prepareDesktopText() }

    private func openPie(_ extra: String = "", settled: Bool = true) throws -> Screen {
        let screen = try make("""
        state items = [["id": "a", "count": 50, "color": "#FF3B30", "badge": "Photos"], ["id": "b", "count": 30, "color": "#34C759"], ["id": "c", "count": 20, "color": "#007AFF"]]
        state total = "1.2 GB"
        on more() { items = [["id": "a", "count": 10, "color": "#FF3B30"], ["id": "b", "count": 30, "color": "#34C759", "badge": "Music"]]; total = "1.3 GB" }
        ZStack { PieChart(items, text: total).frame(width: 300, height: 200).onChange { emit("picked", newValue) }\(extra) }
        """, held: true)
        screen.frame(size, scale: 2, time: 0)
        if settled { settle(screen) }
        return screen
    }

    private func settle(_ screen: Screen, from time: Double = 0, to end: Double = 4) {
        for step in 1...Int((end - time) * 60) { screen.frame(size, scale: 2, time: time + Double(step) / 60) }
    }

    private func pie(_ screen: Screen) throws -> (counts: [Double], radii: [Double], angles: [Double], total: Double, drift: Double, rolls: Bool, leaving: Bool, hovered: String?, badge: String?, opacity: Double?) {
        var r = try XCTUnwrap(screen.hostedPage?.observe([.string("pie"), .int(0)]))
        let sectors = try (0..<XCTUnwrap(r.count())).map { _ in try (XCTUnwrap(r.double()), XCTUnwrap(r.double()), XCTUnwrap(r.double())) }
        let total = try XCTUnwrap(r.double()), drift = try XCTUnwrap(r.double()), rolls = try XCTUnwrap(r.byte()), leaving = try XCTUnwrap(r.byte()), hovered = try XCTUnwrap(r.text())
        return (sectors.map(\.0), sectors.map(\.1), sectors.map(\.2), total, drift, rolls != 0, leaving != 0, hovered.isEmpty ? nil : hovered, r.text(), r.double())
    }

    private func point(_ screen: Screen, _ index: Int) throws -> CGPoint {
        let angle = try pie(screen).angles[index]
        return CGPoint(x: 150 + cos(angle) * 65, y: 100 + sin(angle) * 65)
    }

    func testSlicesCountUpFromTheirMean() throws {
        let screen = try openPie(settled: false)
        XCTAssertEqual(try pie(screen).counts.count, 3)
        XCTAssertTrue(try pie(screen).counts.allSatisfy { abs($0 - 33) <= 1 })
        XCTAssertTrue(try XCTUnwrap(screen.hostedPage).isMoving)
        settle(screen)
        XCTAssertEqual(try pie(screen).counts, [50, 30, 20])
        XCTAssertEqual(try pie(screen).total, 100)
        XCTAssertFalse(try XCTUnwrap(screen.hostedPage).isMoving)
        _ = screen.runtime.handle("more", [])
        screen.frame(size, scale: 2, time: 4)
        let counts = try pie(screen).counts
        XCTAssertEqual(counts[1], 30)
        XCTAssertTrue((11..<50).contains(counts[0]))
        XCTAssertTrue(try pie(screen).rolls)
        settle(screen, from: 4, to: 8)
        XCTAssertEqual(try pie(screen).counts, [10, 30])
        XCTAssertFalse(try pie(screen).rolls)
    }

    func testHoverShrinksTheOtherSlicesAndShowsTheBadge() throws {
        let screen = try openPie()
        screen.move(try point(screen, 0), held: false)
        settle(screen, from: 4, to: 5)
        XCTAssertEqual(try pie(screen).hovered, "a")
        XCTAssertEqual(try pie(screen).radii, [91, 86, 86])
        XCTAssertEqual(try pie(screen).badge, "Photos")
        XCTAssertEqual(try pie(screen).opacity, 1)
        screen.move(try point(screen, 1), held: false)
        settle(screen, from: 5, to: 6)
        XCTAssertEqual(try pie(screen).radii, [86, 91, 86])
        XCTAssertNil(try pie(screen).badge)
        screen.move(CGPoint(x: 150, y: 100), held: false)
        settle(screen, from: 6, to: 7)
        XCTAssertNil(try pie(screen).hovered)
        XCTAssertEqual(try pie(screen).radii, [91, 91, 91])
    }

    func testSlicesThatGrowUnderAStillPointerTakeOverTheHover() throws {
        let screen = try openPie(settled: false), angle = CGFloat.pi / 3 + 2 * .pi * 0.4
        screen.move(CGPoint(x: 150 + cos(angle) * 65, y: 100 + sin(angle) * 65), held: false)
        screen.frame(size, scale: 2, time: 0)
        XCTAssertEqual(try pie(screen).hovered, "b")
        settle(screen)
        XCTAssertEqual(try pie(screen).hovered, "a")
        XCTAssertEqual(try pie(screen).radii, [91, 86, 86])
        XCTAssertFalse(try XCTUnwrap(screen.hostedPage).isMoving)
    }

    func testParticlesStandStillInAnInactiveWindow() throws {
        let folder = try temporaryFolder()
        try Data(#"<svg viewBox="0 0 40 40" width="40" height="40"><circle cx="20" cy="20" r="20"/></svg>"#.utf8).write(to: folder.appendingPathComponent("star.svg"))
        let file = folder.appendingPathComponent("pie.loom")
        try Data(#"PieChart([["id": "a", "count": 3, "color": "red", "particle": "star"], ["id": "b", "count": 1, "color": "blue"]], text: "4").frame(width: 300, height: 200)"#.utf8).write(to: file)
        let screen = try Screen(Options([file.path, "--icons", folder.path]))
        var isActive = true
        screen.painter.glass.keyWindow = { isActive }
        settle(screen)
        XCTAssertEqual(screen.hostedPage?.nextWake, 1.0 / 60)
        let moving = try pie(screen).drift
        screen.frame(size, scale: 2, time: 4.5)
        XCTAssertNotEqual(try pie(screen).drift, moving)
        isActive = false
        screen.frame(size, scale: 2, time: 5)
        XCTAssertNil(screen.hostedPage?.nextWake)
        isActive = true
        screen.frame(size, scale: 2, time: 65)
        XCTAssertEqual(screen.hostedPage?.nextWake, 1.0 / 60)
        XCTAssertEqual(try pie(screen).drift, 4.5, accuracy: 0.001)
    }

    func testAClickPicksTheSliceAndHidesItsBadge() throws {
        let screen = try openPie(), p = try point(screen, 0)
        screen.move(p, held: false)
        settle(screen, from: 4, to: 5)
        screen.click(p)
        screen.frame(size, scale: 2, time: 5.1)
        XCTAssertTrue(try pie(screen).leaving)
        XCTAssertEqual(screen.hostedPage?.nextWake, 1.0 / 60)
        settle(screen, from: 5.1, to: 6)
        XCTAssertNil(screen.hostedPage?.nextWake)
        XCTAssertEqual(events, ["picked a"])
        XCTAssertNil(try pie(screen).badge)
        screen.move(CGPoint(x: p.x + 1, y: p.y), held: false)
        settle(screen, from: 6, to: 7)
        XCTAssertNotNil(try pie(screen).badge)
        screen.click(CGPoint(x: 150, y: 100))
        XCTAssertEqual(events, ["picked a"])
    }

    func testAClickedSliceStaysTheLargeOneUntilThePointerMoves() throws {
        let screen = try openPie(), p = CGPoint(x: 150 + cos(CGFloat.pi / 0.9) * 65, y: 100 + sin(CGFloat.pi / 0.9) * 65)
        screen.move(p, held: false)
        settle(screen, from: 4, to: 5)
        screen.click(p)
        XCTAssertEqual(events, ["picked a"])
        screen.send("more")
        settle(screen, from: 5, to: 9)
        XCTAssertEqual(try pie(screen).hovered, "a")
        XCTAssertEqual(try pie(screen).radii, [91, 86])
        XCTAssertNil(try pie(screen).badge)
        screen.move(CGPoint(x: p.x + 1, y: p.y), held: false)
        settle(screen, from: 9, to: 10)
        XCTAssertEqual(try pie(screen).hovered, "b")
        XCTAssertEqual(try pie(screen).radii, [86, 91])
        XCTAssertEqual(try pie(screen).badge, "Music")
    }

    func testABadgeThatComesUnderAStillPointerIsThereAtOnce() throws {
        let screen = try openPie()
        screen.move(try point(screen, 1), held: false)
        settle(screen, from: 4, to: 5)
        XCTAssertNil(try pie(screen).badge)
        screen.send("more")
        screen.frame(size, scale: 2, time: 5)
        XCTAssertEqual(try pie(screen).badge, "Music")
        XCTAssertEqual(try pie(screen).opacity, 1)
    }

    func testABadgeFadesOutInItsPlaceWhileTheNextOneFadesIn() throws {
        func pictures(_ badge: String) throws -> [TestPNG.Picture] {
            let screen = try make("""
            ZStack { PieChart([["id": "a", "count": 1, "color": "#FF3B30"\(badge)], ["id": "b", "count": 1, "color": "#34C759"\(badge)]], text: "").frame(width: 300, height: 200) }
            """, held: true)
            var now = 0.0
            screen.clock.uptime = { now }
            screen.frame(size, scale: 1, time: 0)
            func draw(_ time: Double) {
                now = time
                screen.move(time < 5 ? CGPoint(x: 94, y: 132) : time < 5.05 ? CGPoint(x: 150, y: 100) : CGPoint(x: 206, y: 68), held: false)
                screen.frame(size, scale: 1, time: time)
            }
            return try [[0, 4, 4.9], [5, 5.05, 5.1], [5.4]].map { times in
                let last = try XCTUnwrap(times.last); times.dropLast().forEach(draw)
                return try XCTUnwrap(TestPNG.decode(paintedData(size) { _ in draw(last) }))
            }
        }
        let shown = try zip(pictures(#", "badge": "Photos""#), pictures("")).map { badge, plain in
            [(87, 136), (212, 63)].map { x, y in
                (-20...20).reduce(0) { sum, step in
                    let a = badge.rgb(x + step, y), b = plain.rgb(x + step, y)
                    return sum + abs(a.r - b.r) + abs(a.g - b.g) + abs(a.b - b.b)
                }
            }
        }
        XCTAssertEqual([shown[0][1], shown[2][0]], [0, 0])
        XCTAssertTrue((shown[0][0] / 5..<shown[0][0] * 4 / 5).contains(shown[1][0]), "\(shown)")
        XCTAssertTrue((shown[2][1] / 5..<shown[2][1] * 4 / 5).contains(shown[1][1]), "\(shown)")
    }

    func testADisabledChartRunsOnlyItsTap() throws {
        let screen = try openPie(".disabled(true).onTap { emit(\"explain\", \"why\") }")
        screen.click(try point(screen, 0))
        XCTAssertEqual(events, ["explain why"])
    }

    private typealias Total = (limit: Double, width: Double, fontSize: Double, cells: [(text: String, x: Double, advance: Double)], glyphs: [(text: String, x: Double)]?)
    private func total(_ screen: Screen, at time: Double) throws -> Total {
        screen.frame(size, scale: 2, time: time)
        var r = try XCTUnwrap(screen.hostedPage?.observe([.string("pieTotal"), .int(0)]))
        let limit = try XCTUnwrap(r.double()), width = try XCTUnwrap(r.double()), font = try XCTUnwrap(r.double())
        let cells = try (0..<XCTUnwrap(r.count())).map { _ in try (XCTUnwrap(r.text()), XCTUnwrap(r.double()), XCTUnwrap(r.double())) }
        return try (limit, width, font, cells, r.count().map { count in try (0..<count).map { _ in try (XCTUnwrap(r.text()), XCTUnwrap(r.double())) } })
    }

    private func total(_ text: String, side: CGFloat = 200) throws -> Total {
        let chart = ##"ZStack { PieChart([["id": "a", "count": 1, "color": "#FF3B30"]], text: "\##(text)").frame(width: \##(side), height: \##(side)) }"##
        return try total(make(chart, held: true), at: 0)
    }

    func testTheTotalFitsTheHoleOfTheRing() throws {
        let short = try total("7 GB")
        XCTAssertEqual(short.fontSize, 15)
        XCTAssertEqual(short.cells.map(\.text), ["7", " ", "G", "B"])
        XCTAssertEqual(short.cells[1].advance, 4)
        let digits = try total("111"), wide = try total("000")
        XCTAssertEqual(digits.width, wide.width)
        let long = try total("123,456 files", side: 100)
        XCTAssertLessThan(long.fontSize, 15)
        XCTAssertLessThanOrEqual(long.width, long.limit)
        let endless = try total(String(repeating: "W", count: 60), side: 60)
        XCTAssertLessThan(endless.fontSize, 6)
    }

    func testTheTotalRollsFromTheDigitsThatWereShown() throws {
        let screen = try openPie()
        XCTAssertFalse(try pie(screen).rolls)
        let before = try total(screen, at: 4)
        screen.send("more")
        let after = try total(screen, at: 4.05)
        XCTAssertEqual(after.cells.map(\.text), ["1", ".", "3", " ", "G", "B"])
        let glyphs = try XCTUnwrap(after.glyphs).filter { $0.text == "1" }
        XCTAssertEqual(glyphs.map(\.x).first ?? -1, Double(after.cells[0].x), accuracy: 0.01)
        XCTAssertEqual(before.cells[0].x, after.cells[0].x)
        settle(screen, from: 4.05, to: 6)
        XCTAssertFalse(try pie(screen).rolls)
    }

    func testShadeDarkensBothEdgesOfTheRing() {
        let bands = PieChartShade.bands(outer: 91)
        XCTAssertEqual(bands.first?.radius, 91)
        XCTAssertEqual(bands.first?.shade ?? 0, 0.325, accuracy: 1e-9)
        XCTAssertEqual(bands.map(\.radius), bands.map(\.radius).sorted(by: >))
        XCTAssertEqual(bands.last?.radius, 50)
        XCTAssertEqual(bands.last?.shade, 1)
        XCTAssertTrue(bands.contains { $0.shade == 0 })
    }

    func testParticlesStayInsideTheirSlice() {
        let sector = PieChartSector(index: 0, count: 1, start: .pi / 3, end: .pi, radius: 90)
        XCTAssertTrue(PieChartShade.holds(sector, angle: 2, distance: 60, reach: 4))
        XCTAssertFalse(PieChartShade.holds(sector, angle: 2, distance: 88, reach: 4))
        XCTAssertFalse(PieChartShade.holds(sector, angle: .pi / 3 + 0.01, distance: 60, reach: 4))
        XCTAssertFalse(PieChartShade.holds(sector, angle: 5, distance: 60, reach: 4))
        let wrapped = PieChartSector(index: 0, count: 1, start: 6, end: 7.2, radius: 90)
        XCTAssertTrue(PieChartShade.holds(wrapped, angle: 0.3, distance: 60, reach: 4))
    }
    func testFixtureModeSettlesTheTotalWithoutRolling() throws {
        let screen = try openPie(settled: false)
        screen.painter.isFixture = true
        settle(screen)
        screen.send("more")
        screen.frame(size, scale: 2, time: 4.05)
        XCTAssertTrue(try !pie(screen).rolls && screen.hostedPage?.isMoving == false)
    }
}
