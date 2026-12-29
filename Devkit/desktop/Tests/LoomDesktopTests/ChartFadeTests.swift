@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
import XCTest

final class ChartFadeTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 400, height: 250) }

    private func open(_ options: String = "") throws -> Screen {
        let days = (0..<10).map { "\(1_704_067_200 + $0 * 86_400).0" }.joined(separator: ", ")
        let values = (1...10).map { "\($0).0" }.joined(separator: ", ")
        return try super.open("""
        state days = [\(days)]
        state series = [["id": "y0", "name": "Joined", "values": [\(values)]], ["id": "y1", "name": "Left", "values": [\(values)]]]
        state loading = false
        state title = ""
        on load() { loading = true }
        on ready() { loading = false }
        on rename() { title = "Views" }
        Chart(type: .percent, series: series, x: days, zoomToPie: true, loading: loading, title: title\(options)).height(250).fillWidth()
        """)
    }

    private typealias Picture = (type: String, slices: [Double])
    private func chart(_ screen: Screen, at time: Double? = nil, sending event: String? = nil) throws -> (current: Picture, previous: Picture?, progress: Double?, zoom: Bool, reduced: Bool) {
        if let event { _ = screen.runtime.handle(event, []) }
        if let time { screen.frame(size, scale: 1, time: time) }
        var r = try XCTUnwrap(screen.hostedPage?.observe([.string("chartTransition"), .int(0)]))
        func flag() throws -> Bool { try XCTUnwrap(r.byte()) != 0 }
        func picture() throws -> Picture { try (XCTUnwrap(r.text()), XCTUnwrap(r.items { $0.double() })) }
        let reduced = try flag(), zoom = try flag(), shown = try picture(), leaving = try flag()
        return try (shown, leaving ? picture() : nil, leaving ? XCTUnwrap(r.double()) : nil, zoom, reduced)
    }

    func testAChartFadesIntoItsPieAndBack() throws {
        let screen = try open()
        XCTAssertNil(try chart(screen).previous)
        screen.click(CGPoint(x: 200, y: 100))
        XCTAssertTrue(try chart(screen).zoom)
        screen.frame(size, scale: 1, time: 1)
        let opening = try chart(screen, at: 1.1), progress = try XCTUnwrap(opening.progress)
        XCTAssertEqual(opening.previous?.type, "Percent")
        XCTAssertEqual(opening.current.type, "Pie")
        XCTAssertGreaterThan(progress, 0)
        XCTAssertLessThan(progress, 1)
        XCTAssertNil(try chart(screen, at: 2).previous)
        let slices = try chart(screen).current.slices
        XCTAssertFalse(slices.isEmpty)
        screen.click(CGPoint(x: 24, y: 20))
        XCTAssertFalse(try chart(screen).zoom)
        let closing = try chart(screen, at: 3)
        XCTAssertEqual(closing.previous?.type, "Pie")
        XCTAssertEqual(closing.previous?.slices, slices)
        XCTAssertTrue(closing.current.slices.isEmpty)
    }

    func testTheChartUnderAFadeTakesTheClicks() throws {
        let screen = try open()
        screen.click(CGPoint(x: 200, y: 100))
        screen.frame(size, scale: 1, time: 1)
        screen.frame(size, scale: 1, time: 1.1)
        screen.click(CGPoint(x: 24, y: 20))
        XCTAssertFalse(try chart(screen).zoom)
    }

    func testAChartFadesInOnceItsDataIsThere() throws {
        let screen = try open()
        XCTAssertNil(try chart(screen, at: 1, sending: "rename").previous)
        XCTAssertNil(try chart(screen, at: 2, sending: "load").previous)
        _ = try chart(screen, at: 3, sending: "ready")
        let fading = try chart(screen, at: 3.1)
        XCTAssertEqual(fading.previous?.type, "loading")
        XCTAssertNotEqual(fading.current.type, "loading")
        XCTAssertNil(try chart(screen, at: 3.3).previous)
    }

    func testStillChartsAndReducedMotionSwitchAtOnce() throws {
        let still = try open(", animated: false")
        still.click(CGPoint(x: 200, y: 100))
        XCTAssertNil(try chart(still, at: 1).previous)
        hold(LoomStandardLibrary.reduceMotionOverride, true) { LoomStandardLibrary.reduceMotionOverride = $0 }
        let reduced = try open()
        reduced.click(CGPoint(x: 200, y: 100))
        XCTAssertTrue(try chart(reduced, at: 1).zoom)
        XCTAssertNil(try chart(reduced).previous)
    }

    func testReducedMotionDuringLoadingSkipsTheRevealFade() throws {
        hold(LoomStandardLibrary.reduceMotionOverride, false) { LoomStandardLibrary.reduceMotionOverride = $0 }
        let screen = try open()
        _ = try chart(screen, at: 1, sending: "load")
        LoomStandardLibrary.reduceMotionOverride = true
        XCTAssertTrue(try chart(screen, at: 1.5).reduced)
        _ = try chart(screen, at: 2, sending: "ready")
        XCTAssertNil(try chart(screen, at: 2.1).previous)
    }
}
