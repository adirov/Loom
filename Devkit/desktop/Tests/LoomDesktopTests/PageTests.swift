import CLoomHost
import LoomCore
@testable import LoomDesktop
import LoomNavigation
@testable import LoomRenderer
@testable import LoomUI
import XCTest

extension DocumentPage {
    fileprivate var x: CGFloat { sequence(first: room as LoomHostView, next: \.superview).reduce(0) { $0 + $1.shownFrame.minX } }
    fileprivate var isMoving: Bool { sequence(first: room as LoomHostView, next: \.superview).contains(where: \.isSliding) }
    fileprivate var isInWindow: Bool { room.window != nil }
    fileprivate var backdrop: Double { host.page?.backdrop.shownOpacity ?? -1 }
    fileprivate var actions: [[String: Value]] { bar("bar")?.fields?["actions"]?.asList?.compactMap(\.fields) ?? [] }
    fileprivate var hasBar: Bool { host.barHeight > 0 }
    fileprivate var band: LoomHostView? { room.subviews.first { $0 !== document && !$0.isHidden } }
    fileprivate var bandOffset: Double? { band?.subviews.first.flatMap { $0.isSliding ? Double($0.shownFrame.minY) : nil } }
    fileprivate var isSearching: Bool { keyView !== document && keyView.screen?.editing == true }

    fileprivate func bar(_ key: String) -> Value? { barView?.runtime.value(of: key) }
}

final class PageTests: DocumentsCase {
    private var titles: [String] = []

    override func setUpWithError() throws {
        try super.setUpWithError()
        let retitle = Desktop.retitle, lift = Screen.reportsLift, ends = Screen.endsScrollAtRest
        Desktop.retitle = { self.titles.append($0) }
        (Screen.reportsLift, Screen.endsScrollAtRest) = (true, false)
        addTeardownBlock { (Desktop.retitle, Screen.reportsLift, Screen.endsScrollAtRest) = (retitle, lift, ends) }
        LoomStandardLibrary.reduceMotionOverride = false
        try write("page", """
        title "Chats"
        state clicks = 0
        state scrolls = 0
        VStack(spacing: 0, alignment: .leading) {
            Rect().frame(width: 60, height: 30).onTap { emit("open", "next") }.id("open")
            Rect().fillWidth().fillHeight().onTap { clicks = clicks + 1 }.onScroll { scrolls = scrolls + 1 }.id("rest")
        }
        """)
    }

    private func open(_ source: String, rests: Bool = true, options: [String] = []) throws -> DocumentPage {
        try write("next", source)
        try start("page", options)
        try tap("open")
        if rests { rest() }
        return try XCTUnwrap(shown)
    }

    private func pan(_ dx: Float, _ dy: Float = 0, at p: CGPoint = CGPoint(x: 240, y: 400)) {
        if let clock = Desktop.screen?.clock, clock.uptime() != 0 {
            clock.uptime = { 0 }
            draw()
        }
        scroll(Float(p.x), Float(p.y), dx, dy, true)
        draw(after: 0.01)
    }

    private func lift() -> Bool {
        defer { draw() }
        return Desktop.stage?.endScroll(.ended) == true || Desktop.screen?.lift() == true
    }

    private func value(_ slot: String) -> Value? { Desktop.layers.last?.document.runtime.value(of: slot) }

    private var base: DocumentPage { Desktop.layers[0] as! DocumentPage }
    private var shown: DocumentPage? { Desktop.layers.last as? DocumentPage }
    private var isTurning: Bool { Desktop.layers.contains { ($0 as? DocumentPage)?.isMoving == true } }
    private var isBack: Bool { Desktop.layers.count == 1 && Desktop.leaving == 0 && !base.isMoving && Desktop.window.documents?.navigation.view.subviews.count == 1 }

    func testAPageWithAFieldFarDownOpensAtItsTop() throws {
        let page = try open("state text = \"\"\nScrollView { VStack(spacing: 0) { Rect().fillWidth().frame(height: 2000).id(\"first\"); TextField(\"Name\", text: $text).id(\"name\") } }.fillWidth().fillHeight()")
        XCTAssertTrue(page.screen.holdsKeyboard)
        XCTAssertGreaterThan(try XCTUnwrap(page.screen.elementFrame("name")).minY, size.height)
    }

    func testTheFirstFieldOfAPageTakesTheKeyboard() throws {
        let views = "state text = \"\"\nstate finds = true\nVStack { TextField(\"Name\", text: $text).id(\"name\"); TextField(\"Next\", text: $text) }"
        let page = try open(views, rests: false)
        XCTAssertTrue(isTurning)
        XCTAssertTrue(page.screen.holdsKeyboard)
        for _ in 0..<5 { draw(after: 0.02) }
        XCTAssertTrue(isTurning)
        Desktop.screen?.type("ab")
        draw()
        XCTAssertEqual(value("text"), .string("ab"))
        XCTAssertFalse(try open("meta acceptsFocus = false\n" + views).screen.holdsKeyboard)
        let found = try open("meta search = \"finds\"\n" + views)
        XCTAssertFalse(found.screen.holdsKeyboard)
        XCTAssertTrue(found.isSearching)
        Desktop.screen?.type("c")
        draw()
        XCTAssertEqual(value("text"), .string(""))
    }

    func testAPushedPageHasABarAndCoversThePageBelow() throws {
        let page = try open("title \"Profile\"\nstate opened = true\nRect().fillWidth().fillHeight().id(\"body\")")
        XCTAssertEqual(page.bar("bar"), .record(["back": .record(["kind": .string("back"), "label": .string("Back")]), "title": .string("Profile"), "status": .string(""), "actions": .list([])]))
        XCTAssertEqual(page.screen.viewport, CGSize(width: 480, height: 576))
        XCTAssertEqual(page.screen.placement.apply(.zero), CGPoint(x: 0, y: 64))
        XCTAssertFalse(page.isMoving)
        XCTAssertFalse(isTurning)
        XCTAssertFalse(base.isInWindow)
        click(CGPoint(x: 240, y: 400))
        scroll(240, 400, 0, -20, true)
        XCTAssertEqual([base.screen.runtime.value(of: "clicks"), base.screen.runtime.value(of: "scrolls")], [.int(0), .int(0)])
        try tap("navigation.back")
        rest()
        XCTAssertTrue(isBack)
        XCTAssertEqual(base.screen.placement.apply(.zero), .zero)
        XCTAssertEqual(titles.first, "Profile")
        XCTAssertEqual(Set(titles.dropFirst()), ["Chats"])
        click(CGPoint(x: 240, y: 400))
        XCTAssertEqual(value("clicks"), .int(1))
    }

    func testAPushedPageTakesEscapeBeforeItGoesBack() throws {
        let page = try search("state panel = true\non key(name) { if name == \"escape\" && panel { panel = false } else { ui.pass() } }", pass: true)
        try press("escape")
        rest()
        XCTAssertTrue(shown === page)
        XCTAssertEqual(value("panel"), .bool(false))
        try press("escape")
        rest()
        XCTAssertTrue(isBack)
    }

    func testPushAndPopMoveBothPagesAndStop() throws {
        let page = try open("title \"Next\"\nRect().fillWidth().fillHeight()", rests: false)
        func check(from start: CGFloat, to end: CGFloat, line: UInt = #line) {
            var last = start
            for step in 1...4 {
                draw(after: step == 1 ? 0.05 : 0.07)
                XCTAssertGreaterThan((last - page.x) * (start - end), 0, line: line)
                XCTAssertEqual(base.x, (page.x - 480) / 3, accuracy: 0.001, line: line)
                if step == 1 { XCTAssertTrue((0.01..<0.99).contains(page.backdrop), line: line) }
                last = page.x
            }
        }
        XCTAssertEqual(page.x, 480)
        check(from: 480, to: 0)
        XCTAssertEqual(page.backdrop, 1)
        XCTAssertTrue(page.isMoving)
        try press("escape")
        XCTAssertEqual(Desktop.layers.count, 2)
        rest()
        XCTAssertFalse(page.isMoving)
        XCTAssertEqual(page.x, 0)
        try press("escape")
        XCTAssertEqual(Desktop.layers.count, 1)
        draw(after: 0.1)
        XCTAssertTrue((1..<479).contains(page.x))
        XCTAssertEqual(base.x, (page.x - 480) / 3, accuracy: 0.001)
        XCTAssertLessThan(page.backdrop, 0.5)
        rest()
        XCTAssertTrue(isBack)
        XCTAssertEqual(base.x, 0)
    }

    func testAPageThatClosesOnItsWayInIsGone() throws {
        let page = try open("on leave() { emit(\"close\") }\nRect().fillWidth().fillHeight()", rests: false)
        draw(after: 0.05)
        let shown = page.x
        XCTAssertGreaterThan(shown, 1)
        page.screen.send("leave")
        draw()
        XCTAssertFalse(page.isInWindow)
        XCTAssertTrue(isBack)
    }

    private func colors(after seconds: Double, at places: [CGFloat]) throws -> [[UInt8]] {
        var step = seconds
        let picture = try paintedData(size) { _ in
            self.draw(after: step)
            step = 0
        }
        let width = Int(size.width)
        let bgra = try capturedPixels(picture, byteCount: width * Int(size.height) * 4) { read in
            _ = try paintedData(size) { _ in read() }
        }
        return places.map { Array(bgra[((400 * width + Int($0)) * 4)...].prefix(3)) }
    }

    func testBothPagesAreDrawnWhereTheyMove() throws {
        try write("page", """
        ZStack(alignment: .topLeading) {
            Rect().fill("#ff0000").fillWidth().fillHeight()
            Rect().fill("#00ff00").frame(width: 60, height: 640).margin(leading: 190)
            Rect().frame(width: 60, height: 30).onTap { emit("open", "next") }.id("open")
        }.fillWidth().fillHeight()
        """)
        try write("next", "title \"Next\"\nRect().fill(\"#0000ff\").fillWidth().fillHeight()")
        let red: [UInt8] = [0, 0, 255], green: [UInt8] = [0, 255, 0], blue: [UInt8] = [255, 0, 0]
        try start()
        try tap("open")
        let next = shown
        for isPush in [true, false] {
            if !isPush {
                rest()
                try press("escape")
            }
            draw(after: 0.1)
            let page = try XCTUnwrap(next), edge = page.x, mark = 190 + base.x
            XCTAssertLessThan(mark + 70, edge)
            let shown = try colors(after: 0, at: [mark - 5, mark + 5, mark + 55, mark + 65, edge - 5, edge + 5, 475])
            XCTAssertEqual(shown, [red, green, green, red, red, blue, blue], "\(isPush)")
        }
    }

    func testThePageBelowTakesClicksWhereItIsSeen() throws {
        let page = try open("state clicks = 0\nRect().fillWidth().fillHeight().onTap { clicks = clicks + 1 }", rests: false)
        draw(after: 0.02)
        XCTAssertGreaterThan(page.x, 5)
        click(CGPoint(x: 5, y: 600))
        XCTAssertEqual([base.screen, page.screen].map { $0.runtime.value(of: "clicks") }, [.int(1), .int(0)])
        rest()
        try press("escape")
        draw(after: 0.1)
        XCTAssertLessThan(page.x, 470)
        click(CGPoint(x: 5, y: 600))
        click(CGPoint(x: 470, y: 600))
        XCTAssertEqual([base.screen, page.screen].map { $0.runtime.value(of: "clicks") }, [.int(2), .int(0)])
    }

    func testReducedMotionMovesNothing() throws {
        LoomStandardLibrary.reduceMotionOverride = true
        let page = try open("Rect().fillWidth().fillHeight()", rests: false)
        XCTAssertFalse(page.isMoving)
        XCTAssertEqual(page.x, 0)
        XCTAssertFalse(isTurning)
        try press("escape")
        XCTAssertTrue(isBack)
        XCTAssertEqual(base.x, 0)
    }

    func testDoneFollowsItsSlotsAndReturnRunsIt() throws {
        let page = try open("""
        title "Name"
        meta done = "Done"
        meta doneState = "save"
        state save = nil
        state name = ""
        state runs = 0
        on done() { runs = runs + 1 }
        on set(value) { save = value }
        VStack { TextField("Name", text: $name).id("field").frame(width: 200, height: 30) }
        """)
        func set(_ state: [String: Value]) {
            page.screen.send("set", [.record(LoomRecord(pairs: state.map { ($0.key, $0.value) }))])
            draw()
        }
        XCTAssertEqual(page.actions.map { $0["title"] }, [.string("Done")])
        try tap("navigation.action.done")
        XCTAssertEqual(value("runs"), .int(1))
        try press("enter")
        XCTAssertEqual(value("runs"), .int(2))
        try tap("field")
        try press("enter")
        XCTAssertEqual(value("runs"), .int(3))
        set(["title": .string("Save"), "enabled": .bool(false)])
        XCTAssertEqual(page.actions.map { [$0["title"], $0["enabled"]] }, [[.string("Save"), .bool(false)]])
        try tap("navigation.action.done")
        try press("enter")
        set(["loading": .bool(true)])
        XCTAssertEqual(page.actions.map { [$0["title"], $0["enabled"], $0["loading"]] }, [[.string("Save"), .bool(false), .bool(true)]])
        try press("enter")
        set(["hidden": .bool(true)])
        XCTAssertTrue(page.actions.isEmpty)
        try press("enter")
        XCTAssertEqual(value("runs"), .int(3))
        set([:])
        XCTAssertEqual(page.actions.map { [$0["title"], $0["enabled"]] }, [[.string("Done"), .bool(true)]])
        try press("enter")
        XCTAssertEqual(value("runs"), .int(4))
    }

    func testDoneEnabledIsASlot() throws {
        let page = try open("meta done = \"Done\"\nmeta doneEnabled = \"ready\"\nstate ready = false\nstate runs = 0\non done() { runs = runs + 1 }\non finish() { ready = true }\nSpacer()")
        try press("enter")
        XCTAssertEqual(value("runs"), .int(0))
        page.screen.send("finish")
        draw()
        try tap("navigation.action.done")
        XCTAssertEqual(value("runs"), .int(1))
    }

    func testTheRightButtonShowsItsMenuBelowItself() throws {
        try write("prelude", "")
        try """
        [{"name": "ui", "summary": "Host", "functions": [
          {"name": "menu", "summary": "Menu", "kind": "action", "access": "user", "parameters": ["event", "items", "hoverEvent", "options"], "parameterTypes": ["string", "[any]", "string", "record"], "optional": 2}
        ]}]
        """.write(to: folder.appendingPathComponent("TelegramLibraries.json"), atomically: true, encoding: .utf8)
        let page = try open("""
        import ui
        meta rightButton = "more"
        state more = ["image": "icon.more", "label": "More"]
        state picked = ""
        on rightButton() { ui.menu("pick", [["id": "a", "title": "A"], ["id": "b", "title": "B"]]) }
        on pick(id) { picked = id }
        Spacer()
        """, options: ["--prelude", path("prelude")])
        XCTAssertEqual(page.actions.map { [$0["image"], $0["label"]] }, [[.string("icon.more"), .string("More")]])
        try tap("navigation.action.rightButton")
        let level = try XCTUnwrap(Desktop.window.menu?.presenter.levels.first), panel = level.surface.panel, frame = panel.convert(panel.bounds, to: nil)
        let button = try place("navigation.action.rightButton")
        XCTAssertEqual(frame.minY, button.maxY, accuracy: 0.6)
        XCTAssertEqual(frame.maxX, button.maxX, accuracy: 0.6)
        let row = level.content.convert(level.content.rect(of: try XCTUnwrap(level.content.element(id: "menu.1"))), to: nil)
        click(CGPoint(x: row.midX, y: row.midY))
        for _ in 0..<3 {
            let turn = expectation(description: "main queue")
            DispatchQueue.main.async { turn.fulfill() }
            wait(for: [turn], timeout: 10)
        }
        XCTAssertEqual(value("picked"), .string("b"))
        XCTAssertNil(page.screen.menuButton)
    }

    func testBarButtonsComeInOrderAndReplaceDone() throws {
        let page = try open("""
        meta done = "Done"
        meta barButtons = "bar"
        state editing = false
        state log = ""
        state bar = []
        on set(list) { bar = list }
        on barButton(id) { log = log + id }
        Spacer()
        """)
        XCTAssertTrue(page.actions.isEmpty)
        func item(_ fields: [(String, Value)]) -> Value { .record(LoomRecord(pairs: fields)) }
        page.screen.send("set", [.list([item([("id", .string("s")), ("image", .string("icon.search"))]), item([("id", .string("h")), ("title", .string("Hidden")), ("hidden", .bool(true))]),
                                         item([("id", .string("m")), ("title", .string("Menu")), ("menu", .bool(true))]), item([("id", .string("e")), ("title", .string("Edit")), ("enabled", .bool(false))])])])
        draw()
        XCTAssertEqual(page.actions.map { $0["id"] }, [.string("s"), .string("m"), .string("e")])
        try tap("navigation.action.s")
        try tap("navigation.action.e")
        let menu = try place("navigation.action.m")
        for kind: UInt32 in 0...1 { mouse(kind, Float(menu.midX), Float(menu.midY), 0, 1, 0) }
        XCTAssertEqual(value("log"), .string("sm"))
        mouse(2, Float(menu.midX), Float(menu.midY), 0, 1, 0)
        XCTAssertEqual(value("log"), .string("sm"))
    }

    func testAPopoverOfABarButtonHangsFromIt() throws {
        try write("popover", "meta presentation = \"popover\"\nmeta width = 100\nmeta height = 80\nSpacer()")
        let page = try open("meta done = \"Done\"\non done() { emit(\"open\", \"popover\") }\nRect().fillWidth().fillHeight().onTap {}")
        try tap("navigation.action.done")
        let button = try place("navigation.action.done")
        XCTAssertEqual(Desktop.card?.box.minY, button.maxY + 4)
        draw()
        XCTAssertNotNil(Desktop.card)
        try press("escape")
        XCTAssertNil(Desktop.card)
        XCTAssertEqual(Desktop.layers.count, 2)
    }

    func testAListScrollsUnderTheBar() throws {
        let page = try open("title \"Rows\"\nScrollView { VStack(spacing: 0) { for i in range(0, 40) { Rect().frame(height: 30).fillWidth().id(\"row \\(i)\") } } }")
        XCTAssertEqual(page.screen.viewport, size)
        XCTAssertEqual(page.screen.elementFrame("row 0")?.minY, 50)
        XCTAssertEqual(page.bar("edge"), .null)
        pan(0, -20)
        draw()
        XCTAssertEqual(page.screen.elementFrame("row 0")?.minY, 30)
        XCTAssertEqual(page.bar("edge")?.asList?.count, 2)
    }

    func testTheBarFollowsTheSelectedListInAPager() throws {
        let page = try open("""
        state tab = 0
        Pager(selection: $tab) {
            ScrollView { Rect().fillWidth().frame(height: 1000).id("first") }
            ScrollView {
                List(spacing: 0) {
                    for i in range(0, 25) key i { Rect().fillWidth().frame(height: 40).id("row \\(i)") }
                }
            }
            Rect().fillWidth().fillHeight()
        }.fillWidth().fillHeight()
        """)
        for _ in 0..<4 { pan(-75) }
        XCTAssertEqual(page.screen.elementFrame("first")?.minY, 50)
        XCTAssertEqual(page.screen.elementFrame("row 0")?.minY, 50)
        _ = lift()
        rest()
        XCTAssertEqual(page.screen.runtime.value(of: "tab"), .int(1))
        XCTAssertEqual(page.screen.elementFrame("row 0")?.minY, 50)
        pan(0, -20)
        draw()
        XCTAssertEqual(page.screen.elementFrame("row 0")?.minY, 30)
        XCTAssertEqual(page.bar("edge")?.asList?.count, 2)
        _ = lift()
        func switchTo(_ index: Int) {
            page.screen.change(0) { $0.set("tab", .int(index)) }
            draw()
            rest()
        }
        switchTo(2)
        XCTAssertEqual(page.screen.placement.apply(.zero).y, 64)
        XCTAssertEqual(page.bar("edge"), .null)
        switchTo(1)
        XCTAssertEqual(page.screen.elementFrame("row 0")?.minY, 30)
        try press("end")
        rest()
        XCTAssertEqual(page.screen.elementFrame("row 24")?.maxY, size.height)
        switchTo(2)
        switchTo(1)
        XCTAssertEqual(page.screen.elementFrame("row 24")?.maxY, size.height)
    }

    func testASwipeFollowsTheFingersAndGoesBack() throws {
        let page = try open("Rect().fillWidth().fillHeight()")
        for dx: Float in [4, 0, 30, 60, 60] { pan(dx) }
        XCTAssertEqual(page.x, 150)
        XCTAssertEqual(base.x, -110)
        XCTAssertTrue(lift())
        XCTAssertEqual(Desktop.layers.count, 1)
        XCTAssertEqual(page.x, 150)
        rest()
        XCTAssertTrue(isBack)
        XCTAssertFalse(lift())
    }

    func testAShortSwipeReturns() throws {
        let page = try open("Rect().fillWidth().fillHeight()")
        for dx: Float in [4, 0, 30, 30] { pan(dx) }
        draw(after: 1)
        pan(0.5)
        XCTAssertEqual(page.x, 60.5)
        XCTAssertTrue(lift())
        draw(after: 0.1)
        XCTAssertTrue((1..<60).contains(page.x))
        rest()
        XCTAssertFalse(page.isMoving)
        XCTAssertEqual(Desktop.layers.count, 2)
        XCTAssertNil(page.bandOffset)
    }

    func testOnlyAHorizontalGestureOverNothingThatSwipesGoesBack() throws {
        let page = try open("""
        VStack(spacing: 0) {
            ScrollView(.horizontal) { HStack(spacing: 0) { for i in range(0, 20) { Rect().frame(width: 60, height: 100) } } }.fillWidth().frame(height: 100)
            Rect().fillWidth().fillHeight()
        }
        """)
        for (first, p) in [((Float(0), Float(5)), CGPoint(x: 240, y: 400)), ((-5, 0), CGPoint(x: 240, y: 400)), ((5, 0), CGPoint(x: 240, y: 100))] {
            pan(first.0, first.1, at: p)
            for _ in 0..<4 { pan(60, at: p) }
            XCTAssertFalse(page.isMoving)
            _ = lift()
        }
        XCTAssertEqual(Desktop.layers.count, 2)
        for _ in 0..<6 { pan(60) }
        XCTAssertGreaterThan(page.x, 0)
        _ = lift()
        XCTAssertEqual(Desktop.layers.count, 1)
    }

    func testADocumentStartedByItselfHasABarOnlyForItsButtons() throws {
        try start()
        XCTAssertFalse(base.hasBar)
        XCTAssertTrue(base.screen.isInWindow)
        try write("alone", "title \"Name\"\nmeta done = \"Done\"\nstate runs = 0\non done() { runs = runs + 1 }\nSpacer()")
        try start("alone")
        let page = base
        XCTAssertEqual(page.bar("bar")?.fields?["back"], nil)
        XCTAssertFalse(page.isMoving)
        try tap("navigation.action.done")
        XCTAssertEqual(value("runs"), .int(1))
        try press("escape")
        XCTAssertEqual(Desktop.layers.count, 1)
        let fixture = try Screen(Options([path("alone"), "--fixture"]))
        XCTAssertTrue(try Desktop.start(with: fixture) === fixture)
    }

    func testAShotShowsAPageAtRest() throws {
        try write("next", "title \"Next\"\nmeta done = \"Done\"\nstate runs = 0\non done() { runs = runs + 1 }\nRect().fill(runs > 0 ? \"#00ff00\" : \"#ff0000\").fillWidth().fillHeight()")
        func shot(_ steps: String...) throws -> Data {
            let picture = folder.appendingPathComponent("picture.png"), options = try Options([path("page"), "--tap", "open"] + steps + ["--shot", picture.path]), ahead = Desktop.ahead
            defer { Desktop.ahead = ahead }
            XCTAssertTrue(try Desktop.run(Desktop.start(with: Screen(options)), options))
            return try Data(contentsOf: picture)
        }
        let opened = try shot()
        XCTAssertEqual(opened, try shot("--wait", "1"))
        XCTAssertNotEqual(opened, try shot("--tap", "navigation.action.done"))
        XCTAssertEqual(try shot("--tap", "navigation.back"), try shot("--key", "escape"))
    }

    func testARightToLeftPageComesFromTheOtherSide() throws {
        try "{\"direction\": \"rtl\"}".write(to: folder.appendingPathComponent("next.mock.json"), atomically: true, encoding: .utf8)
        let page = try open("Rect().fillWidth().fillHeight()", rests: false)
        XCTAssertEqual(page.x, -480)
        rest()
        XCTAssertGreaterThan(try place("navigation.back").minX, 400)
        for dx: Float in [-4, 0, -30] { pan(dx) }
        XCTAssertEqual(page.x, -30)
        _ = lift()
    }

    func testAPageThatClosesUnderTheFingersLeavesTheOthersAlone() throws {
        try write("last", "on leave() { emit(\"close\") }\nRect().fillWidth().fillHeight()")
        let middle = try open("Rect().fillWidth().fillHeight().onTap { emit(\"open\", \"last\") }.id(\"more\")")
        try tap("more")
        rest()
        let last = try XCTUnwrap(shown)
        for dx: Float in [4, 0, 30] { pan(dx) }
        last.screen.send("leave")
        draw()
        XCTAssertFalse(last.isInWindow)
        for _ in 0..<50 { pan(30) }
        XCTAssertFalse(isTurning)
        XCTAssertFalse(middle.isMoving)
        XCTAssertEqual(middle.x, 0)
        _ = lift()
        XCTAssertEqual(Desktop.layers.count, 2)
    }

    func testPagesStackAndEachReturnsToTheOneBelow() throws {
        try write("last", "title \"Last\"\nRect().fillWidth().fillHeight()")
        let middle = try open("title \"Middle\"\nRect().fillWidth().fillHeight().onTap { emit(\"open\", \"last\") }.id(\"more\")", rests: false)
        draw(after: 0.05)
        click(CGPoint(x: 470, y: 400))
        draw(after: 0.05)
        XCTAssertEqual(Desktop.layers.count, 3)
        XCTAssertTrue(middle.isMoving)
        rest()
        XCTAssertFalse(isTurning)
        XCTAssertFalse(middle.isInWindow)
        try press("escape")
        rest()
        XCTAssertTrue(shown === middle)
        XCTAssertFalse(middle.isMoving)
        XCTAssertFalse(base.isInWindow)
        XCTAssertEqual(middle.x, 0)
        try press("escape")
        rest()
        XCTAssertTrue(isBack)
        XCTAssertEqual(titles.last, "Chats")
    }

    func testAMissingOrLongTitleLeavesTheButtonsAlone() throws {
        prepareDesktopText()
        let buttons = "meta barButtons = \"bar\"\nstate bar = [[\"id\": \"a\", \"title\": \"Select all\"], [\"id\": \"b\", \"title\": \"Archive\"]]\nSpacer()"
        var page = try open(buttons)
        XCTAssertEqual(page.bar("bar")?.fields?["title"], .string(""))
        page = try open("title \"Name\"\n" + buttons)
        let middle = try place("navigation.title")
        XCTAssertEqual(middle.midX, 240, accuracy: 1)
        let trailing = 490 - (try place("navigation.action.a").minX)
        size.width = 2 * trailing + middle.width - 20
        draw()
        draw()
        let aside = try place("navigation.title")
        XCTAssertEqual(aside.width, middle.width)
        XCTAssertEqual(aside.maxX, size.width - trailing, accuracy: 1)
        size.width = 62 + trailing + 40
        page = try open("title \"A title that is far too long for a narrow window\"\n" + buttons)
        let back = try place("navigation.back"), title = try place("navigation.title")
        let first = try place("navigation.action.a"), second = try place("navigation.action.b")
        XCTAssertEqual(back.minX, 12)
        XCTAssertEqual(second.maxX, size.width - 12)
        XCTAssertEqual(second.minX - first.maxX, 10)
        XCTAssertLessThanOrEqual(title.width, 41)
        XCTAssertGreaterThan(title.width, 20)
        XCTAssertGreaterThanOrEqual(title.minX, back.maxX + 10)
        XCTAssertLessThanOrEqual(title.maxX, first.minX - 9)
        XCTAssertEqual(title.height, middle.height)
    }

    func testAModalOverAPageLeavesItInPlace() throws {
        try write("modal", "meta presentation = \"modal\"\nmeta height = 100\nSpacer()")
        let page = try open("title \"Name\"\nRect().fillWidth().fillHeight().onTap { emit(\"open\", \"modal\") }.id(\"body\")")
        try tap("body")
        XCTAssertNotNil(Desktop.card)
        XCTAssertFalse(page.isMoving)
        XCTAssertEqual(page.screen.placement.apply(.zero), CGPoint(x: 0, y: 64))
        for _ in 0..<4 { pan(60) }
        XCTAssertFalse(page.isMoving)
        _ = lift()
        try press("escape")
        XCTAssertNil(Desktop.card)
        XCTAssertTrue(shown === page)
        try press("escape")
        rest()
        XCTAssertTrue(isBack)
    }

    func testAPageKeepsTheExactColorOfItsBackground() throws {
        try write("plain", "title \"Plain\"\nmeta background = \"#efeff3\"\nSpacer()")
        try write("alone", "meta background = \"#efeff3\"\nSpacer()")
        for name in ["plain", "alone"] {
            let picture = try XCTUnwrap(TestPNG.decode(try shot(name))), color = picture.rgb(20, 400)
            XCTAssertEqual([color.r, color.g, color.b], [239, 239, 243], name)
        }
    }

    func testAClearPageStandsOnTheBackgroundOfTheWindow() throws {
        let page = try open("meta background = \"clear\"\nSpacer()")
        XCTAssertEqual(page.host.backdorColor, .ink(page.screen.ink("background")))
        XCTAssertFalse(base.isInWindow)
    }

    func testAPageMayCloseAndOpenAnotherAtOnce() throws {
        try write("last", "title \"Last\"\nSpacer()")
        _ = try open("on swap() { emit(\"close\")\n emit(\"open\", \"last\") }\nSpacer()")
        Desktop.layers.last?.screen.send("swap")
        rest()
        XCTAssertEqual(Desktop.layers.map(\.screen.title), ["Chats", "Last"])
        XCTAssertFalse(isTurning)
        XCTAssertEqual(Desktop.screen?.nestedScreens.contains { $0 === shown?.screen }, true)
    }

    func testAScreenOfTheListOpensWithoutABackButton() throws {
        try write("next", "title \"Next\"\nSpacer()")
        try write("done", "title \"Edit\"\nmeta done = \"Done\"\nSpacer()")
        try start()
        try Desktop.show(Screen(Options([path("next")])), from: base.screen, asPage: false)
        draw()
        XCTAssertEqual(shown?.hasBar, false)
        XCTAssertEqual(shown?.screen.viewport, size)
        try press("escape")
        XCTAssertTrue(isBack)
        try Desktop.show(Screen(Options([path("done")])), from: base.screen, asPage: false)
        draw()
        let page = try XCTUnwrap(shown)
        XCTAssertFalse(page.isMoving)
        XCTAssertNil(page.bar("bar")?.fields?["back"])
        try press("escape")
        XCTAssertTrue(isBack)
    }

    func testAClosingModalFadesOverThePageAndAPopoverLeavesWithIt() throws {
        try write("modal", "meta presentation = \"modal\"\nmeta height = 100\nSpacer()")
        try write("popover", "meta presentation = \"popover\"\nmeta width = 100\nmeta height = 80\nSpacer()")
        let page = try open("""
        VStack(spacing: 0) {
            Rect().fillWidth().frame(height: 60).onTap { emit("open", "modal") }.id("modal")
            Rect().fillWidth().frame(height: 60).onTap { emit("open", "popover") }.id("popover")
        }
        """)
        try tap("modal")
        rest()
        try press("escape")
        XCTAssertEqual(Desktop.leaving, 1)
        XCTAssertEqual(page.screen.placement.apply(.zero), CGPoint(x: 0, y: 64))
        rest()
        XCTAssertEqual(Desktop.leaving, 0)
        try tap("popover")
        rest()
        XCTAssertNotNil(Desktop.card)
        Desktop.close(page.screen)
        draw()
        XCTAssertTrue(page.isInWindow)
        XCTAssertEqual(Desktop.leaving, 1)
        rest()
        XCTAssertEqual(Desktop.leaving, 0)
        XCTAssertTrue(isBack)
    }

    func testAPageTakesThePlaceOfTheModalThatOpensIt() throws {
        try write("modal", "meta presentation = \"modal\"\nmeta height = 100\nRect().fillWidth().fillHeight().onTap { emit(\"open\", \"next\") }.id(\"more\")")
        try write("next", "title \"Next\"\nSpacer()")
        try write("page", "Rect().fillWidth().fillHeight().onTap { emit(\"open\", \"modal\") }.id(\"open\")")
        try start()
        try tap("open")
        rest()
        XCTAssertNotNil(Desktop.card)
        try tap("more")
        XCTAssertEqual(try XCTUnwrap(shown).screen.title, "Next")
        rest()
        XCTAssertNil(Desktop.card)
        XCTAssertEqual([Desktop.layers.count, Desktop.leaving], [2, 0])
        try press("escape")
        rest()
        XCTAssertTrue(isBack)
    }

    private func openWithAFlight() throws -> DocumentPage {
        try write("page", """
        ZStack(alignment: .topLeading) {
            Rect().fill("#ff0000").frame(width: 50, height: 40).margin(leading: 30, top: 20)
                .flightSource("photo").onTap { emit("launchFlight", "photo"); emit("open", "next") }.id("open")
        }.fillWidth().fillHeight()
        """)
        return try open("""
        title "Next"
        state seen = nil
        ZStack(alignment: .topLeading) {
            Rect().fill("#0000ff").frame(width: 50, height: 40).margin(leading: 200, top: 100)
                .flightTarget("photo", hold: 0.6).onFlight { seen = landing }
        }.fillWidth().fillHeight()
        """, rests: false)
    }

    func testAViewFliesIntoAnOpeningPageAtItsFinalPlace() throws {
        let page = try openWithAFlight()
        draw(after: 0.02)
        XCTAssertTrue(page.isMoving)
        XCTAssertTrue(page.screen.isFlightLanding("photo"))
        let landing = try XCTUnwrap(page.screen.runtime.value(of: "seen")?.fields)
        XCTAssertEqual(["x", "y"].map { landing[$0]?.asDouble }, [30 - 200, 20 - 164] as [Double?])
        draw(after: 0.1)
        XCTAssertGreaterThan(page.x, 0)
        XCTAssertTrue(page.screen.isFlightLanding("photo"))
        draw(after: 0.6)
        draw()
        XCTAssertFalse(page.screen.isFlightLanding("photo"))
        XCTAssertFalse(page.isMoving)
        XCTAssertNotEqual(Desktop.screen?.flights?.isIdle, false)
    }

    func testAPageThatLeavesTakesTheViewInTheAirAlong() throws {
        let page = try openWithAFlight()
        draw(after: 0.45)
        XCTAssertFalse(page.isMoving)
        XCTAssertTrue(page.screen.isFlightLanding("photo"))
        try press("escape")
        XCTAssertTrue(page.isInWindow)
        XCTAssertFalse(page.screen.isFlightLanding("photo"))
        rest()
        XCTAssertTrue(isBack)
        XCTAssertNotEqual(Desktop.screen?.flights?.isIdle, false)
    }

    func testEachWindowTurnsItsOwnPages() throws {
        try write("next", "title \"Next\"\nSpacer()")
        try start()
        let other = try Desktop.openWindow(Screen(Options([path("page")])))
        addTeardownBlock {
            other.perform { Desktop.endDocuments() }
            Desktop.windows[other.id] = nil
            Desktop.window = Desktop.main
        }
        LoomHostMotion.now = { self.time }
        other.perform { draw() }
        try tap("open")
        draw(after: 0.05)
        XCTAssertTrue(isTurning)
        XCTAssertEqual([Desktop.layers.count, other.layers.count], [2, 1])
        try other.perform {
            XCTAssertFalse(isTurning)
            try tap("open")
            rest()
            XCTAssertEqual(shown?.isMoving, false)
        }
        rest()
        try press("escape")
        draw(after: 0.05)
        XCTAssertTrue(base.isMoving)
        XCTAssertEqual((other.layers.last as? DocumentPage)?.isMoving, false)
        XCTAssertEqual([Desktop.layers.count, other.layers.count], [1, 2])
        rest()
        XCTAssertTrue(isBack)
    }

    private final class Trace {
        weak var page: DocumentPage?
        weak var screen: Screen?

        init(_ page: DocumentPage?) { (self.page, screen) = (page, page?.screen) }

        var isGone: Bool { page == nil && screen == nil }
    }

    private var pages: [DocumentPage] { Desktop.layers.compactMap { $0 as? DocumentPage } }

    func testAHundredPagesInOneFrameGoAway() throws {
        try write("page", "on go() { emit(\"open\", \"next\") }\nSpacer()")
        try write("next", "title \"Next\"\nmeta done = \"Done\"\nSpacer()")
        try start()
        for _ in 0..<100 { base.screen.send("go") }
        let traces = Desktop.layers.dropFirst().map { Trace($0 as? DocumentPage) }
        XCTAssertEqual(traces.count, 100)
        draw()
        rest()
        XCTAssertEqual(pages.filter(\.isInWindow).count, 1)
        for _ in 0..<100 { XCTAssertTrue(Desktop.close()) }
        draw()
        XCTAssertEqual(Desktop.layers.count, 1)
        rest()
        XCTAssertTrue(isBack)
        XCTAssertEqual(traces.filter { !$0.isGone }.count, 0)
    }

    func testOnlyTheLastOfManyPagesStaysInTheWindow() throws {
        try write("page", "on go() { emit(\"open\", \"next\") }\nSpacer()")
        try write("next", "title \"Next\"\nSpacer()")
        try start()
        for _ in 0..<40 {
            base.screen.send("go")
            draw(after: 1.0 / 60)
        }
        rest()
        XCTAssertEqual(pages.filter(\.isInWindow).count, 1)
        try press("escape")
        rest()
        XCTAssertFalse(isTurning)
        XCTAssertEqual(shown?.x, 0)
    }

    func testAWindowMayChangeItsWidthWhilePagesMove() throws {
        let page = try open("Rect().fillWidth().fillHeight()", rests: false)
        draw(after: 0.05)
        XCTAssertTrue(page.isMoving)
        size.width = 900
        draw(after: 0.01)
        rest()
        XCTAssertEqual([page.x, page.screen.viewport.width], [0, 900])
        try press("escape")
        draw(after: 0.05)
        XCTAssertTrue(page.isInWindow)
        size.width = 480
        draw(after: 0.01)
        rest()
        XCTAssertFalse(page.isInWindow)
        XCTAssertTrue(isBack)
        XCTAssertEqual([base.x, base.screen.viewport.width], [0, 480])
    }

    func testAPageCoveredBeforeItsFirstFrameIsAtRestWhenItReturns() throws {
        try write("page", "on go() { emit(\"open\", \"next\") }\nSpacer()")
        try write("next", "title \"Next\"\nSpacer()")
        try start()
        base.screen.send("go")
        base.screen.send("go")
        let first = try XCTUnwrap(pages.dropFirst().first)
        rest()
        rest()
        try press("escape")
        rest()
        XCTAssertTrue(shown === first)
        XCTAssertFalse(first.isMoving)
        XCTAssertEqual(first.x, 0)
    }

    private func search(_ body: String = "", pass: Bool = false) throws -> DocumentPage {
        try write("prelude", "")
        try """
        [{"name": "ui", "summary": "Host", "functions": [{"name": "pass", "summary": "Pass", "kind": "action", "access": "user"}]}]
        """.write(to: folder.appendingPathComponent("TelegramLibraries.json"), atomically: true, encoding: .utf8)
        return try open((pass ? "import ui\n" : "") + """
        title "People"
        meta search = "searching"
        meta barButtons = "bar"
        state searching = false
        state query = ""
        state log = []
        state clicks = 0
        state bar = [["id": "search", "title": "Search"]]
        on barButton(id) { searching = !searching }
        on search(text) { query = text; log = log + [text] }
        \(body)
        VStack(spacing: 0) {
            for name in filter(["Anna", "Boris", "Clara"], n => contains(lower(n), lower(query))) key name { Text(name).frame(height: 60).fillWidth().onTap { clicks = clicks + 1 }.id(name) }
            Text("Six people were removed").selectable().id("total")
            Spacer()
        }.fillWidth()
        """, options: pass ? ["--prelude", path("prelude")] : [])
    }

    private func toggleSearch() throws {
        try tap("navigation.action.search")
        rest()
    }

    private func type(_ text: String) {
        Desktop.screen?.type(text)
        draw()
    }

    private var log: Value? { value("log") }

    func testTheSearchOfAPageRunsWhileTheUserTypesAndEscapeEndsIt() throws {
        let page = try search()
        XCTAssertNil(page.band)
        try toggleSearch()
        XCTAssertEqual(try place("navigation.search.band"), CGRect(x: 0, y: 64, width: 480, height: 50))
        XCTAssertTrue(page.isSearching)
        XCTAssertEqual((page.keyView.screen?.accessNodes() ?? []).filter { $0.element.style.id.hasPrefix("navigation.search") }.map(\.label), ["Search", "Close"])
        XCTAssertEqual(log, .list([]))
        type("a")
        type("n")
        XCTAssertEqual(log, .list([.string("a"), .string("an")]))
        XCTAssertEqual(["Anna", "Boris", "Clara"].map(page.screen.hasElement), [true, false, false])
        try press("escape")
        XCTAssertEqual([value("searching"), value("query")], [.bool(false), .string("")])
        rest()
        XCTAssertNil(page.band)
        XCTAssertFalse(page.isSearching)
        XCTAssertTrue(page.screen.hasElement("Boris"))
        XCTAssertEqual(Desktop.layers.count, 2)
        try toggleSearch()
        XCTAssertEqual(page.keyView.screen?.text("navigation.search"), "")
        try press("escape")
        rest()
        try press("escape")
        XCTAssertEqual(Desktop.layers.count, 1)
    }

    func testTheSearchBandSlidesUnderTheBar() throws {
        let page = try search(), curve = LoomTimingCurve(.named("easeOut"))
        func offset() -> Double? { page.bandOffset }
        try tap("navigation.action.search")
        XCTAssertEqual(offset() ?? 0, -50, accuracy: 0.001)
        draw(after: 0.1)
        let half = -50 * (1 - curve.value(at: 0.5))
        XCTAssertEqual(offset() ?? 0, half, accuracy: 0.001)
        try tap("navigation.action.search")
        XCTAssertEqual(offset() ?? 0, half, accuracy: 0.001)
        draw(after: 0.1)
        XCTAssertEqual(offset() ?? 0, half - (50 + half) * curve.value(at: 0.5), accuracy: 0.001)
        draw(after: 0.11)
        XCTAssertNil(page.bandOffset)
        XCTAssertNil(page.band)
        LoomStandardLibrary.reduceMotionOverride = true
        try tap("navigation.action.search")
        XCTAssertNotNil(page.band)
        XCTAssertNil(offset())
    }

    func testTheEndOfASearchClearsTheQueryOnce() throws {
        let page = try search()
        try toggleSearch()
        type("b")
        try toggleSearch()
        XCTAssertEqual(log, .list([.string("b"), .string("")]))
        try toggleSearch()
        XCTAssertEqual(page.keyView.screen?.text("navigation.search"), "")
        try tap("navigation.search.cancel")
        rest()
        XCTAssertEqual(value("searching"), .bool(false))
        XCTAssertEqual(log, .list([.string("b"), .string(""), .string("")]))
        try toggleSearch()
        try toggleSearch()
        XCTAssertEqual(log?.asList?.count, 3)
    }

    func testSelectedTextKeepsTheKeyboardFromTheSearch() throws {
        let page = try search()
        try toggleSearch()
        XCTAssertTrue(page.isSearching)
        _ = try paintedData(size) { _ in
            self.draw()
            guard let text = page.screen.elementFrame("total") else { return }
            self.click(CGPoint(x: text.minX + 2, y: 64 + text.midY), clicks: 2)
        }
        XCTAssertEqual(page.screen.selectedText, "Six")
        XCTAssertFalse(page.isSearching)
        click(CGPoint(x: 240, y: 600))
        draw()
        XCTAssertNil(page.screen.selectedText)
        XCTAssertTrue(page.isSearching)
    }

    func testTheSearchTakesTheKeyboardWhenItOpens() throws {
        for selects in [false, true] {
            let page = try search("on key(name) { if name == \"search\" { searching = !searching } else { ui.pass() } }", pass: true)
            if selects {
                _ = try paintedData(size) { _ in
                    self.draw()
                    guard let text = page.screen.elementFrame("total") else { return }
                    self.click(CGPoint(x: text.minX + 2, y: 64 + text.midY), clicks: 2)
                }
                XCTAssertEqual(page.screen.selectedText, "Six")
            } else {
                try press("tab")
            }
            try press("f", 18)
            rest()
            type("a")
            XCTAssertTrue(page.isSearching)
            XCTAssertEqual(value("query"), .string("a"))
        }
    }

    func testTheSearchKeepsTheKeyboardOfItsPage() throws {
        try write("card", "meta presentation = \"modal\"\nstate note = \"\"\nTextField(\"Note\", text: $note).id(\"note\")")
        let page = try search("on show() { emit(\"open\", \"card\") }")
        try toggleSearch()
        click(CGPoint(x: 240, y: 84))
        XCTAssertEqual(value("clicks"), .int(0))
        click(CGPoint(x: 240, y: 160))
        draw()
        XCTAssertEqual(value("clicks"), .int(1))
        type("a")
        XCTAssertEqual(value("query"), .string("a"))
        page.screen.send("show")
        rest()
        XCTAssertFalse(page.isSearching)
        try tap("note")
        type("x")
        XCTAssertEqual(value("note"), .string("x"))
        XCTAssertTrue(Desktop.close())
        rest()
        type("n")
        XCTAssertEqual(value("query"), .string("an"))
        try press("tab")
        XCTAssertFalse(page.isSearching)
        XCTAssertEqual(page.screen.focused?.style.id, "Anna")
        try press("escape")
        XCTAssertNil(page.screen.focused)
        XCTAssertTrue(page.isSearching)
        XCTAssertEqual(value("searching"), .bool(true))
        try tap("navigation.back")
        XCTAssertFalse(page.isSearching)
        rest()
        XCTAssertTrue(isBack)
    }

    func testThePageTakesKeysOfItsSearchFirst() throws {
        let page = try search("""
        meta returnKey = "send"
        state keys = ""
        on send() { keys = keys + "sent " }
        on key(name) { if name == "search" { searching = !searching } else if name == "up" || name == "escape" && query == "ab" { keys = keys + name + " " } else { ui.pass() } }
        """, pass: true)
        func control(_ letter: String) throws {
            try press(letter, 18)
            rest()
        }
        try control("f")
        XCTAssertTrue(page.isSearching)
        type("abc")
        for name in ["up", "backspace", "enter", "escape"] { try press(name) }
        XCTAssertEqual([value("query"), value("keys")], [.string("ab"), .string("up sent escape ")])
        try control("f")
        XCTAssertFalse(page.isSearching)
        XCTAssertEqual(value("query"), .string(""))
    }

    func testAPageThatCannotPassKeysLeavesTheEditingKeysToItsSearch() throws {
        _ = try search("state keys = \"\"\non key(name) { keys = keys + name }")
        try toggleSearch()
        type("ab")
        for name in ["backspace", "left", "down", "escape"] { try press(name) }
        XCTAssertEqual([value("keys"), value("searching")], [.string("down"), .bool(false)])
        XCTAssertEqual(log, .list([.string("ab"), .string("a"), .string("")]))
    }

    func testAPageThatOpensInItsSearchShowsItAtOnce() throws {
        try write("alone", "title \"Name\"\nmeta search = \"searching\"\nstate searching = true\nstate query = \"\"\non search(text) { query = text }\nSpacer()")
        try start("alone")
        let page = base
        XCTAssertTrue(page.isSearching)
        XCTAssertNil(page.bandOffset)
        type("q")
        XCTAssertEqual(value("query"), .string("q"))
        try press("escape")
        XCTAssertEqual(value("searching"), .bool(false))
    }
}
