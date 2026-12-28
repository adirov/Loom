import LoomCompiler
import XCTest
@testable import LoomDesktop
@testable import LoomRenderer

final class HostWindowTests: DocumentsCase {
    override func setUpWithError() throws {
        try super.setUpWithError()
        size = CGSize(width: 400, height: 300)
        try write("page", #"""
        title "Page"
        state name = "Anna"
        state count = 0
        VStack(alignment: .leading) {
            Button("Open") { emit("openWindow", "second", ["name": name]) }.id("open")
            Button("Count") { count += 1 }.id("count")
            if count > 0 { Rect().frame(width: 20, height: 20).flightTarget("box", hold: 5) }
        }
        """#)
        try write("second", #"""
        title "Second"
        requires name
        state name = nil
        state count = 0
        VStack(alignment: .leading) {
            Button("Count") { count += 1 }.id("count")
            Button("Modal") { emit("open", "card") }.id("modal")
            Button("Close") { emit("close") }.id("close")
            Button("Fly") { emit("launchFlight", "box", ["timeout": 9]) }.id("fly").flightSource("box")
            if count > 0 { Rect().frame(width: 20, height: 20).flightTarget("box", hold: 5) }
        }
        """#)
        try write("card", #"""
        title "Card"
        meta presentation = "modal"
        Text("Card").frame(width: 100, height: 40).id("text")
        """#)
        time = 1
        addTeardownBlock { [retitle = Desktop.retitle] in Desktop.retitle = retitle }
        Desktop.screen = try Desktop.start(with: Screen(Options([path("page")])))
        draw()
    }

    private func escape() throws { key(0, UInt32(try XCTUnwrap(Screen.keys.firstIndex(of: "escape"))), 0) }

    private func count() -> Int? { Desktop.layers.first?.screen.runtime.value(of: "count")?.asInt }

    private func open() throws -> HostWindow {
        try tap("open")
        let made = try XCTUnwrap(Desktop.windows.values.first { $0.id != 0 })
        made.perform { draw() }
        return made
    }

    func testADocumentOpensInAWindowOfItsOwn() throws {
        let page = Desktop.screen, second = try open()
        XCTAssertTrue(Desktop.window === Desktop.main && Desktop.screen === page)
        XCTAssertEqual(Desktop.layers.count, 1)
        XCTAssertEqual(second.layers.first?.screen.runtime.value(of: "name")?.asString, "Anna")
        XCTAssertEqual(second.screen?.title, "Second")
    }

    func testClicksStayInTheirWindow() throws {
        let second = try open()
        try second.perform {
            try tap("count")
            try tap("count")
            XCTAssertEqual(count(), 2)
        }
        XCTAssertEqual(count(), 0)
        try tap("count")
        XCTAssertEqual(count(), 1)
        XCTAssertEqual(second.perform(count), 2)
    }

    func testACardCoversOnlyItsWindow() throws {
        let second = try open()
        try second.perform { try tap("modal") }
        XCTAssertEqual(second.layers.count, 2)
        XCTAssertEqual(Desktop.layers.count, 1)
        XCTAssertNil(Desktop.card)
        try escape()
        XCTAssertEqual(second.layers.count, 2)
        try second.perform(escape)
        XCTAssertEqual(second.layers.count, 1)
        try second.perform(escape)
        XCTAssertEqual(second.layers.count, 1)
        XCTAssertNotNil(second.screen)
    }

    func testTheSizeOfAWindowIsItsOwn() throws {
        let second = try open()
        second.perform { frame(200, 150, 2, 1) }
        XCTAssertEqual(Desktop.window.size, CGSize(width: 400, height: 300))
        XCTAssertEqual(second.size, CGSize(width: 200, height: 150))
    }

    func testTheTitleFollowsTheScreenAfterTheWindowOpened() throws {
        var titles: [String] = []
        Desktop.retitle = { titles.append("\(Desktop.window.id) \($0)") }
        let second = try open()
        XCTAssertEqual(titles, [])
        let other = try Screen(document: LoomCompiler.compile("Text(\"\")"), title: "Other", size: CGSize(width: 100, height: 100), state: [:])
        second.perform { Desktop.screen = other }
        XCTAssertEqual(titles, ["\(second.id) Other"])
    }

    func testTheFirstWindowIsNotClosedByItsDocument() throws {
        let second = try open()
        XCTAssertFalse(Desktop.close())
        XCTAssertEqual(Desktop.layers.count, 1)
        XCTAssertTrue(Desktop.windows[second.id] === second)
    }

    func testAViewFliesOnlyInsideItsWindow() throws {
        let second = try open()
        try second.perform { try tap("fly") }
        XCTAssertEqual(second.screen?.isFlightPending("box"), true)
        try tap("count")
        XCTAssertNil(Desktop.main.flights)
        XCTAssertEqual(second.screen?.isFlightPending("box"), true)
        try second.perform { try tap("count") }
        XCTAssertEqual(second.screen?.isFlightLanding("box"), true)
        XCTAssertNil(Desktop.main.flights)
    }

    func testAWindowThatClosesEndsItsFlights() throws {
        for lands in [false, true] {
            let second = try open(), screen = try XCTUnwrap(second.screen)
            try second.perform {
                try tap("fly")
                if lands { try tap("count") }
            }
            let flights = try XCTUnwrap(second.flights)
            XCTAssertFalse(flights.isIdle)
            second.ended()
            Desktop.windows[second.id] = nil
            XCTAssertTrue(flights.isIdle)
            XCTAssertTrue(flights.held.isEmpty)
            XCTAssertNil(flights.next)
            XCTAssertFalse(screen.isFlightPending("box") || screen.isFlightLanding("box"))
            XCTAssertTrue(second.shown.isEmpty)
        }
    }

    func testALateEventOfADocumentReachesItsOwnWindow() throws {
        let second = try open(), document = try XCTUnwrap(second.layers.first?.screen)
        XCTAssertEqual(document.emitted?("launchFlight", [.string("box")]), true)
        XCTAssertEqual(second.screen?.isFlightPending("box"), true)
        XCTAssertEqual(document.emitted?("open", [.string("card")]), true)
        XCTAssertEqual(second.layers.count, 2)
        XCTAssertEqual(Desktop.layers.count, 1)
        XCTAssertTrue(Desktop.window === Desktop.main)
    }

    func testAFailedDocumentOpensNoWindow() throws {
        try write("page", #"VStack { Button("Open") { emit("openWindow", "second") }.id("open") }"#)
        Desktop.screen = try Desktop.start(with: Screen(Options([path("page")])))
        draw()
        try tap("open")
        XCTAssertEqual(Desktop.windows.count, 1)
    }
}
