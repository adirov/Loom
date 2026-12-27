import LoomCore
@testable import LoomDesktop
@testable import LoomRenderer
import LoomUI
import XCTest

final class PageSectionsTests: DocumentsCase {
    override func setUpWithError() throws {
        try super.setUpWithError()
        let retitle = Desktop.retitle, lift = Screen.reportsLift, ends = Screen.endsScrollAtRest
        Desktop.retitle = { _ in }
        (Screen.reportsLift, Screen.endsScrollAtRest) = (true, false)
        addTeardownBlock { (Desktop.retitle, Screen.reportsLift, Screen.endsScrollAtRest) = (retitle, lift, ends) }
        LoomStandardLibrary.reduceMotionOverride = false
        try write("page", "title \"Chats\"\nRect().frame(width: 60, height: 30).onTap { emit(\"open\", \"tabs\") }.id(\"open\")")
        try write("list", """
        state name = ""
        state clicks = 0
        state calls = []
        on appear() { calls = calls + ["appear"] }
        on reappear() { calls = calls + ["reappear"] }
        on disappear() { calls = calls + ["disappear"] }
        ScrollView {
            List(spacing: 0) { for i in range(0, 60) key i { Rect().frame(height: 40).fillWidth().onTap { clicks = clicks + 1 }.id("row-" + i) } }
        }
        """)
        try write("form", """
        state name = ""
        state text = ""
        VStack(spacing: 0, alignment: .leading) {
            TextField(text: $text).frame(width: 200, height: 30).id("field")
            Rect().frame(width: 60, height: 30).onTap { emit("open", "next") }.id("next")
            Rect().frame(width: 60, height: 30).onTap { emit("close") }.id("close")
        }
        """)
        try write("next", "title \"Next\"\nRect().fillWidth().fillHeight()")
    }

    private static let three = #"[["screen": "list", "name": "a"], ["screen": "list", "name": "b"], ["screen": "form", "name": "c"]]"#

    private func open(titles: String = #"["One", "Two", "Three"]"#, screens: String = three, selected: Int = 0, more: String = "", body: String = "Spacer()") throws -> DocumentPage {
        try write("tabs", """
        title "Tabs"
        meta sections = "tabs"
        meta sectionScreens = \(screens)
        state tabs = ["titles": \(titles), "selected": \(selected), "label": "Kinds"]
        state calls = []
        on section(index) { calls = calls + [index] }
        \(more)
        \(body)
        """)
        try start()
        try tap("open")
        settle()
        return try XCTUnwrap(Desktop.layers.last as? DocumentPage)
    }

    override func press(_ name: String, _ modifiers: UInt32 = 0) throws {
        key(0, UInt32(try XCTUnwrap(Screen.keys.firstIndex(of: name), name)), modifiers)
        settle()
    }

    private func settle() {
        draw(after: 0.5)
        draw(after: 0.5)
        draw()
    }

    private func pan(_ dx: Float, _ dy: Float = 0, at p: CGPoint = CGPoint(x: 240, y: 400)) {
        if let clock = Desktop.screen?.clock, clock.uptime() != 0 {
            clock.uptime = { 0 }
            draw()
        }
        scroll(Float(p.x), Float(p.y), dx, dy, true)
        draw(after: 0.01)
    }

    private func lift() {
        _ = Desktop.stage?.endScroll(.ended) == true || Desktop.screen?.lift() == true
        settle()
    }

    private func pick(_ index: Int, in page: DocumentPage) throws {
        let control = try XCTUnwrap(page.barView?.screen?.elementFrame("navigation.sections")), count = CGFloat(try XCTUnwrap(page.sections?.titles.count))
        click(CGPoint(x: control.minX + control.width * (CGFloat(index) + 0.5) / count, y: control.midY))
        settle()
    }

    private func sections(_ page: DocumentPage) throws -> DocumentSections { try XCTUnwrap(page.sections) }
    private func calls(_ screen: Screen?) -> [Value] { screen?.runtime.value(of: "calls")?.asList ?? [] }
    private func slot(_ page: DocumentPage) -> Int? { page.screen.runtime.value(of: "tabs")?.fields?["selected"]?.asInt }
    private func offset(_ screen: Screen?) -> CGFloat? { screen.flatMap { $0.fitList(in: size, inset: DocumentBar.inset, scale: 1, time: time).list?.scrollOffset.y } }
    private func isDrawn(_ screen: Screen?, on page: DocumentPage) -> Bool { page.sections?.sections.contains { $0?.screen === screen && $0?.pane.window != nil } == true }

    func testTheTitlesStandInTheBarInPlaceOfTheTitle() throws {
        let page = try open()
        let control = try XCTUnwrap(page.barView?.screen?.elementFrame("navigation.sections"))
        XCTAssertNil(page.barView?.screen?.elementFrame("navigation.title"))
        XCTAssertEqual(control.midX, 240, accuracy: 1)
        XCTAssertEqual(control.midY, DocumentBar.height / 2, accuracy: 1)
        XCTAssertEqual(try sections(page).sections.map { $0?.screen.runtime.value(of: "name")?.asString }, ["a", "b", "c"])
        XCTAssertTrue(isDrawn(try sections(page).sections[0]?.screen, on: page))
        XCTAssertFalse(isDrawn(try sections(page).sections[1]?.screen, on: page))
        XCTAssertEqual(calls(page.screen), [])
        XCTAssertEqual(calls(try sections(page).sections[0]?.screen), [.string("appear")])
    }

    func testAClickOpensASectionAndTellsTheDocument() throws {
        let page = try open(), sections = try sections(page)
        try pick(1, in: page)
        XCTAssertEqual(slot(page), 1)
        XCTAssertEqual(calls(page.screen), [.int(1)])
        XCTAssertTrue(isDrawn(sections.sections[1]?.screen, on: page))
        XCTAssertFalse(isDrawn(sections.sections[0]?.screen, on: page))
        XCTAssertEqual(calls(sections.sections[0]?.screen), [.string("appear"), .string("disappear")])
        XCTAssertEqual(calls(sections.sections[1]?.screen), [.string("appear")])
        try pick(1, in: page)
        XCTAssertEqual(calls(page.screen), [.int(1)])
        click(CGPoint(x: 240, y: 400))
        XCTAssertEqual(sections.sections[1]?.screen.runtime.value(of: "clicks"), .int(1))
        XCTAssertEqual(sections.sections[0]?.screen.runtime.value(of: "clicks"), .int(0))
        try pick(0, in: page)
        XCTAssertEqual(calls(sections.sections[0]?.screen).last, .string("reappear"))
    }

    func testEachSectionKeepsItsStateAndScrollPosition() throws {
        let page = try open(), sections = try sections(page)
        click(CGPoint(x: 240, y: 400))
        pan(0, -300)
        lift()
        let first = try XCTUnwrap(offset(sections.sections[0]?.screen))
        XCTAssertGreaterThan(first, 100)
        try pick(1, in: page)
        XCTAssertEqual(offset(sections.sections[1]?.screen), 0)
        pan(0, -120)
        lift()
        let second = try XCTUnwrap(offset(sections.sections[1]?.screen))
        try pick(0, in: page)
        XCTAssertEqual(offset(sections.sections[0]?.screen), first)
        XCTAssertEqual(sections.sections[0]?.screen.runtime.value(of: "clicks"), .int(1))
        try pick(1, in: page)
        XCTAssertEqual(offset(sections.sections[1]?.screen), second)
    }

    func testTabGoesRoundAndShiftTabTheSameWayAsOnTheMac() throws {
        let page = try open()
        try press("tab")
        XCTAssertEqual(slot(page), 1)
        try press("tab", 1)
        XCTAssertEqual(slot(page), 2)
        try tap("field")
        try press("tab")
        XCTAssertEqual(slot(page), 0)
        XCTAssertEqual(calls(page.screen), [.int(1), .int(2), .int(0)])
        try press("tab", 2)
        XCTAssertEqual(slot(page), 0)
    }

    func testASwipeTurnsToTheNextSection() throws {
        let page = try open(), sections = try sections(page)
        for _ in 0..<6 { pan(-50) }
        XCTAssertEqual(slot(page), 0)
        XCTAssertTrue(isDrawn(sections.sections[0]?.screen, on: page) && isDrawn(sections.sections[1]?.screen, on: page))
        let place = try XCTUnwrap(page.barView?.runtime.value(of: "place")?.asDouble)
        XCTAssertTrue((0.3..<1).contains(place), "\(place)")
        lift()
        XCTAssertEqual(slot(page), 1)
        XCTAssertEqual(calls(page.screen), [.int(1)])
        XCTAssertFalse(isDrawn(sections.sections[0]?.screen, on: page))
        XCTAssertTrue(Desktop.layers.count == 2)
    }

    func testAShortOrCancelledSwipeReturns() throws {
        let page = try open(), sections = try sections(page)
        for _ in 0..<3 { pan(-10) }
        draw(after: 0.3)
        lift()
        XCTAssertEqual(slot(page), 0)
        for _ in 0..<6 { pan(-50) }
        _ = Desktop.stage?.endScroll(.cancelled)
        settle()
        XCTAssertEqual(slot(page), 0)
        XCTAssertEqual(page.barView?.runtime.value(of: "place")?.asDouble, 0)
        XCTAssertEqual(calls(page.screen), [])
        XCTAssertFalse(isDrawn(sections.sections[1]?.screen, on: page))
        XCTAssertEqual(calls(sections.sections[1]?.screen), [])
    }

    func testOnlyTheFirstSectionSwipesBack() throws {
        let page = try open(selected: 1)
        for _ in 0..<6 { pan(50) }
        lift()
        XCTAssertEqual(slot(page), 0)
        XCTAssertEqual(Desktop.layers.count, 2)
        for _ in 0..<6 { pan(60) }
        lift()
        XCTAssertEqual(Desktop.layers.count, 1)
    }

    func testPagingTurnedOffLeavesTheClickAndTab() throws {
        let page = try open(selected: 1, more: "meta sectionsPaging = \"paging\"\nstate paging = false")
        for dx: Float in [-60, 60] {
            for _ in 0..<6 { pan(dx) }
            lift()
            XCTAssertEqual(slot(page), 1)
        }
        XCTAssertEqual(Desktop.layers.count, 2)
        try press("tab")
        XCTAssertEqual(slot(page), 2)
        try pick(0, in: page)
        XCTAssertEqual(slot(page), 0)
        page.screen.runtime.set("paging", .bool(true))
        for _ in 0..<6 { pan(-60) }
        lift()
        XCTAssertEqual(slot(page), 1)
    }

    func testTheDocumentSwitchesTheSectionItself() throws {
        let page = try open(more: "on go(index) { tabs.selected = index }"), sections = try sections(page)
        page.screen.send("go", [.int(2)])
        settle()
        XCTAssertTrue(isDrawn(sections.sections[2]?.screen, on: page))
        XCTAssertEqual(calls(page.screen), [])
        page.screen.send("go", [.int(99)])
        settle()
        XCTAssertEqual(sections.selected, 2)
    }

    func testOneTitleAndNoTitles() throws {
        let page = try open(titles: #"["Only"]"#, screens: #"[["screen": "list"]]"#)
        XCTAssertNotNil(page.barView?.screen?.elementFrame("navigation.sections"))
        try press("tab")
        XCTAssertEqual(calls(page.screen), [])
        for _ in 0..<6 { pan(60) }
        lift()
        XCTAssertEqual(Desktop.layers.count, 1)
        let late = try open(titles: "[]", more: "on load() { tabs.titles = [\"One\", \"Two\", \"Three\"] }")
        XCTAssertNil(late.barView?.screen?.elementFrame("navigation.sections"))
        XCTAssertEqual(calls(try sections(late).sections[0]?.screen), [])
        late.screen.send("load")
        settle()
        XCTAssertNotNil(late.barView?.screen?.elementFrame("navigation.sections"))
        XCTAssertEqual(calls(try sections(late).sections[0]?.screen), [.string("appear")])
    }

    func testADocumentWithoutATitleIsNotReached() throws {
        let page = try open(titles: #"["One", "Two"]"#)
        try press("tab")
        try press("tab")
        XCTAssertEqual(slot(page), 0)
        XCTAssertEqual(calls(page.screen), [.int(1), .int(0)])
        try press("tab")
        for _ in 0..<6 { pan(-50) }
        lift()
        XCTAssertEqual(slot(page), 1)
        XCTAssertEqual(calls(page.screen), [.int(1), .int(0), .int(1)])
        XCTAssertEqual(calls(try sections(page).sections[2]?.screen), [])
    }

    func testManyTitlesScrollBetweenTheButtons() throws {
        let names = (0..<30).map { "\"Section \($0)\"" }.joined(separator: ", "), screens = (0..<30).map { "[\"screen\": \"list\", \"name\": \"\($0)\"]" }.joined(separator: ", ")
        let page = try open(titles: "[\(names)]", screens: "[\(screens)]", more: "meta done = \"Done\"\non done() { calls = calls + [\"done\"] }\non go(index) { tabs.selected = index }")
        let control = try XCTUnwrap(page.barView?.screen?.elementFrame("navigation.sections")), back = try XCTUnwrap(page.barView?.screen?.elementFrame("navigation.back"))
        let done = try XCTUnwrap(page.barView?.screen?.elementFrame("navigation.action.done"))
        XCTAssertGreaterThanOrEqual(control.minX, back.maxX)
        XCTAssertLessThanOrEqual(control.maxX, done.minX)
        page.screen.send("go", [.int(29)])
        settle()
        XCTAssertTrue(isDrawn(try sections(page).sections[29]?.screen, on: page))
        try press("tab")
        XCTAssertEqual(slot(page), 0)
        try tap("navigation.action.done")
        try press("enter")
        XCTAssertEqual(calls(page.screen), [.int(0), .string("done"), .string("done")])
        try tap("navigation.back")
        settle()
        XCTAssertEqual(Desktop.layers.count, 1)
    }

    func testAMissingDocumentLeavesItsSectionEmpty() throws {
        let page = try open(screens: #"[["screen": "list"], ["screen": "nothing"], ["screen": "form"]]"#), sections = try sections(page)
        XCTAssertEqual(notes.filter { $0.contains("nothing") }.count, 1, "\(notes)")
        try press("tab")
        XCTAssertEqual(slot(page), 1)
        XCTAssertNil(sections.section)
        try press("tab")
        XCTAssertTrue(isDrawn(sections.sections[2]?.screen, on: page))
    }

    func testASectionOpensAndClosesPages() throws {
        let page = try open(selected: 2)
        try tap("next")
        settle()
        XCTAssertEqual(Desktop.layers.count, 3)
        try press("escape")
        XCTAssertEqual(Desktop.layers.count, 2)
        XCTAssertTrue(isDrawn(try sections(page).sections[2]?.screen, on: page))
        try tap("close")
        settle()
        XCTAssertEqual(Desktop.layers.count, 1)
    }

    func testALeavingPageTellsItsSection() throws {
        let page = try open(), first = try sections(page).sections[0]?.screen
        try tap("navigation.back")
        settle()
        XCTAssertEqual(calls(first), [.string("appear"), .string("disappear")])
    }

    func testTheBodyShowsBelowTheSections() throws {
        let page = try open(more: "meta sectionsBottom = \"bottom\"\nstate bottom = 0", body: "VStack { Spacer(); Rect().frame(height: 50).fillWidth().onTap { calls = calls + [\"bar\"] }.id(\"panel\") }.fillWidth().fillHeight()")
        click(CGPoint(x: 240, y: 620))
        XCTAssertEqual(calls(page.screen), [])
        page.screen.runtime.set("bottom", .int(50))
        settle()
        click(CGPoint(x: 240, y: 620))
        XCTAssertEqual(calls(page.screen), [.string("bar")])
    }

    func testRightToLeftSectionsComeFromTheOtherSide() throws {
        try "{\"direction\": \"rtl\"}".write(to: folder.appendingPathComponent("tabs.mock.json"), atomically: true, encoding: .utf8)
        let page = try open()
        XCTAssertTrue(page.screen.rightToLeft)
        for _ in 0..<6 { pan(50) }
        lift()
        XCTAssertEqual(slot(page), 1)
        for _ in 0..<6 { pan(-50) }
        lift()
        XCTAssertEqual(slot(page), 0)
        XCTAssertEqual(Desktop.layers.count, 2)
    }

    func testAScreenReaderFindsTheTitlesAndOnlyTheSelectedSection() throws {
        try write("words", "state name = \"\"\nText(\"Words of \" + name)")
        let page = try open(screens: #"[["screen": "words", "name": "a"], ["screen": "words", "name": "b"]]"#, body: "Text(\"Covered body\")")
        func labels() -> [String] { (Desktop.screen?.accessNodes() ?? []).map(\.label) }
        XCTAssertEqual(Set(["One", "Two", "Three", "Words of a"]).subtracting(labels()), [], "\(labels())")
        XCTAssertFalse(labels().contains("Words of b") || labels().contains("Covered body"), "\(labels())")
        try press("tab")
        XCTAssertTrue(labels().contains("Words of b"))
        XCTAssertFalse(labels().contains("Words of a"))
    }

    func testAPageSetsItsTitlesWhenItAppears() throws {
        try write("tabs", """
        title "Statistics"
        meta sections = "tabs"
        meta sectionScreens = visible()
        state extra = true
        state calls = []
        state tabs = ["titles": ["One"], "selected": 0, "label": "Kinds"]
        func visible() = filter([
            ["screen": "list", "title": "One", "name": "a", "shown": true],
            ["screen": "list", "title": "Two", "name": "b", "shown": extra],
            ["screen": "list", "title": "Three", "name": "c", "shown": !extra]
        ], section => section.shown)
        on appear() { tabs.titles = map(visible(), "title"); calls = calls + ["appear"] }
        on disappear() { calls = calls + ["disappear"] }
        Spacer()
        """)
        try start()
        try tap("open")
        settle()
        let page = try XCTUnwrap(Desktop.layers.last as? DocumentPage)
        XCTAssertEqual(try sections(page).titles, ["One", "Two"])
        XCTAssertEqual(try sections(page).sections.count, 2)
        XCTAssertEqual(calls(page.screen), [.string("appear")])
        try pick(1, in: page)
        XCTAssertTrue(isDrawn(try sections(page).sections[1]?.screen, on: page))
        try tap("navigation.back")
        settle()
        XCTAssertEqual(calls(page.screen), [.string("appear"), .string("disappear")])
    }

    func testAFrameLaysOutNoSectionThatHasNotBeenShown() throws {
        let page = try open(), sections = try sections(page)
        for screen in sections.screens { screen.runtime.set("name", .string("changed")) }
        settle()
        XCTAssertEqual(sections.sections.map { $0?.screen.runtime.hasPendingChanges }, [false, true, true])
        pan(-50)
        pan(-50)
        draw()
        XCTAssertEqual(sections.sections.map { $0?.screen.runtime.hasPendingChanges }, [false, false, true])
        lift()
        for screen in sections.screens { screen.runtime.set("name", .string("again")) }
        settle()
        XCTAssertEqual(sections.sections.map { $0?.screen.runtime.hasPendingChanges }, [false, false, true])
    }

    func testAFieldLosesTheKeyboardWithItsSection() throws {
        let page = try open(selected: 2), form = try XCTUnwrap(try sections(page).sections[2]?.screen)
        try tap("field")
        XCTAssertTrue(form.editing && form.hasKeyboard())
        try press("tab")
        XCTAssertEqual(slot(page), 0)
        XCTAssertFalse(form.editing || form.hasKeyboard())
        XCTAssertTrue(try XCTUnwrap(sections(page).sections[0]?.screen).hasKeyboard())
        page.screen.runtime.set("tabs", .record(["titles": .list(["One", "Two", "Three"].map(Value.string)), "selected": .int(2)]))
        settle()
        XCTAssertFalse(form.editing)
        try tap("field")
        XCTAssertTrue(form.editing && form.hasKeyboard())
    }

    func testTabStaysWithTextThatIsBeingComposed() throws {
        let page = try open(selected: 2), form = try XCTUnwrap(try sections(page).sections[2]?.screen)
        try tap("field")
        form.painter.field?.edit.mark(nil, with: "ni", selected: 2..<2)
        XCTAssertTrue(Desktop.screen?.keepsShortcuts == true)
        try press("tab")
        XCTAssertEqual(slot(page), 2)
        form.painter.field?.edit.unmark()
        try press("tab")
        XCTAssertEqual(slot(page), 0)
    }

    func testTurningInTheMiddleOfASwipe() throws {
        for turnsByKey in [true, false] {
            let page = try open(more: "on go(index) { tabs.selected = index }"), sections = try sections(page)
            for _ in 0..<5 { pan(-50) }
            if turnsByKey { try press("tab") } else { page.screen.send("go", [.int(2)]) }
            settle()
            lift()
            let selected = turnsByKey ? 1 : 2
            XCTAssertEqual(slot(page), selected)
            XCTAssertEqual(calls(page.screen), turnsByKey ? [.int(1)] : [])
            XCTAssertEqual(page.barView?.runtime.value(of: "section")?.asInt, selected)
            XCTAssertEqual(page.barView?.runtime.value(of: "place")?.asDouble, Double(selected))
            XCTAssertEqual(sections.sections.map { isDrawn($0?.screen, on: page) }, [0, 1, 2].map { $0 == selected }, "\(turnsByKey) \(selected)")
        }
    }

    func testADocumentWithoutSectionScreensHasNoBarOfItsOwn() throws {
        try write("page", "title \"Alone\"\nmeta sections = \"tabs\"\nstate tabs = [\"titles\": [\"One\"], \"selected\": 0]\nRect().frame(width: 60, height: 30)")
        try start()
        XCTAssertEqual((Desktop.layers.last as? DocumentPage)?.host.barHeight, 0)
        XCTAssertNil((Desktop.layers.last as? DocumentPage)?.sections)
    }

    func testSectionsWithoutDocumentsKeepTheTitle() throws {
        let page = try open(screens: "[]")
        XCTAssertNil(page.sections)
        XCTAssertNotNil(page.barView?.screen?.elementFrame("navigation.title"))
    }
}
