@testable import LoomDesktop
@testable import LoomRenderer
import LoomCore
@testable import LoomNavigation
@testable import LoomUI
import XCTest

class DocumentMenuCase: DocumentsCase {
    var events: [String] = []
    let spot = CGPoint(x: 40, y: 30)

    override func setUpWithError() throws {
        prepareDesktopText()
        try super.setUpWithError()
        PressFades.areInstant = true
        size = CGSize(width: 480, height: 400)
        try "".write(to: folder.appendingPathComponent("prelude.loom"), atomically: true, encoding: .utf8)
        try """
        [{"name": "ui", "summary": "Host", "functions": [
          {"name": "menu", "summary": "Menu", "kind": "action", "access": "user", "parameters": ["event", "items", "hoverEvent", "options"], "parameterTypes": ["string", "[any]", "string", "record"], "optional": 2},
          {"name": "menu", "summary": "Menu", "kind": "async", "access": "user", "parameters": ["items"], "parameterTypes": ["[any]"], "returnType": "any"},
          {"name": "menuUpdate", "summary": "Update", "kind": "action", "access": "user", "parameters": ["items"], "parameterTypes": ["[any]"]}
        ]}]
        """.write(to: folder.appendingPathComponent("TelegramLibraries.json"), atomically: true, encoding: .utf8)
    }

    var menu: DocumentMenu? { Desktop.window.menu.flatMap { $0.isShown ? $0 : nil } }
    var levels: [LoomMenuPresenter.Level] { menu?.presenter.levels ?? [] }

    func open(_ source: String, rightToLeft: Bool = false) throws {
        try write("page", "import ui\n" + source)
        var options = ["--prelude", folder.appendingPathComponent("prelude.loom").path]
        if rightToLeft {
            try write("mirrored", "")
            let mock = folder.appendingPathComponent("page.mirrored.json")
            try "{\"direction\": \"rtl\"}".write(to: mock, atomically: true, encoding: .utf8)
            options += ["--mock", mock.path]
        }
        try start("page", options)
        Desktop.layers.first?.opens = { [unowned self] name, arguments in
            events.append(([name] + arguments.map(\.text)).joined(separator: " "))
            return true
        }
        draw()
    }

    func page(_ items: String) -> String {
        """
        on picked(id) { emit("pick", id) }
        on opened() { emit("opened") }
        on closed() { emit("closed") }
        Rect().fillWidth().fillHeight().onMenu { ui.menu("picked", \(items), "", ["open": "opened", "close": "closed"]) }.onTap { emit("tap") }
        """
    }

    let actions = """
    ["Reply", ["separator": true], ["title": "Info", "header": true], ["title": "Pin", "id": "pin", "enabled": false], ["title": "Mute", "id": "mute", "items": [["title": "Hour", "id": 60], ["title": "Day", "id": 1440]]], ["title": "Delete", "id": "delete", "destructive": true]]
    """

    func openMenu() {
        click(spot, button: 1)
        draw(after: 1)
    }

    func box(_ level: Int = 0) throws -> CGRect {
        let panel = try XCTUnwrap(levels.indices.contains(level) ? levels[level] : nil, "level \(level)").surface.panel
        return panel.convert(panel.bounds, to: nil)
    }

    func place(_ level: Int, _ id: String) throws -> CGRect {
        let view = try XCTUnwrap(levels.indices.contains(level) ? levels[level] : nil, "level \(level)").content
        return view.convert(view.rect(of: try XCTUnwrap(view.element(id: id), id)), to: nil)
    }

    func middle(_ level: Int, _ row: Int) throws -> CGPoint {
        let frame = try place(level, "menu.\(row)")
        return CGPoint(x: frame.midX, y: frame.midY)
    }

    func rest(_ seconds: Double) {
        RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds))
        draw(after: seconds)
    }

    func keys(_ names: String..., modifiers: UInt32 = 0) throws {
        for name in names { try press(name, modifiers) }
    }

    func type(_ text: String, session: UInt32 = 0) {
        typeText(0, session: session, text: text)
        draw()
    }

    func titles(_ level: Int = 0) -> [String] { levels.indices.contains(level) ? levels[level].entries.map(\.title) : [] }
    func selected() -> [Int?] { levels.map(\.selected) }

    func delivered() -> [String] {
        rest(0.01)
        return events
    }
}

final class DocumentMenuTests: DocumentMenuCase {
    func testARightClickOpensTheMenuAndAPickRunsItsHandler() throws {
        try open(page(actions))
        openMenu()
        XCTAssertEqual(titles(), ["Reply", "", "Info", "Pin", "Mute", "Delete"])
        XCTAssertEqual(try box().minX, spot.x + 2, accuracy: 0.5)
        XCTAssertEqual(try box().minY, spot.y, accuracy: 0.5)
        XCTAssertEqual(delivered(), ["opened"])
        for row in [2, 3] {
            click(try middle(0, row))
            XCTAssertNotNil(menu, "\(row)")
        }
        click(try middle(0, 5))
        XCTAssertNil(menu)
        openMenu()
        click(try middle(0, 0))
        XCTAssertEqual(delivered(), ["opened", "pick delete", "closed", "opened", "pick 0", "closed"])
    }

    func testAClickOutsideOnlyClosesTheMenu() throws {
        try open(page(actions))
        openMenu()
        XCTAssertEqual(delivered(), ["opened"])
        click(try middle(0, 3))
        click(CGPoint(x: 440, y: 380))
        XCTAssertNil(menu)
        XCTAssertEqual(delivered(), ["opened", "closed"])
        click(CGPoint(x: 440, y: 380))
        XCTAssertEqual(delivered().last, "tap")
    }

    func testTheHoverIsUnderThePointerAfterTheMenuCloses() throws {
        let row = "Rect().fillWidth().frame(height: 50).hoverColor(\"text@0.1\").onMenu { ui.menu(\"picked\", [[\"title\": \"A\", \"items\": [\"B\"]]]) }.id(\"row.\\(i)\")"
        try open("on picked(id) { }\nVStack(spacing: 0) { for i in range(0, 7) key i { \(row) } }.fillHeight(alignment: .top)")
        try XCTUnwrap(Desktop.documents).window.root.addSubview(TestSheet(frame: CGRect(x: 400, y: 0, width: 80, height: 50)))
        draw()
        for (path, id, opensSubmenu, clicks) in [([325], "row.6", false, false), ([325], "row.6", true, true), ([375], nil, true, false), ([375], nil, false, true), ([325, 25], nil, false, false), ([325, 25], nil, false, true), ([], nil, false, false)] as [([CGFloat], String?, Bool, Bool)] {
            openMenu()
            if opensSubmenu { try keys("down", "right") }
            for y in path { move(to: CGPoint(x: 440, y: y)) }
            if path.isEmpty { mouse(3, 0, 0, 0, 1, 0) }
            if clicks, let y = path.last { click(CGPoint(x: 440, y: y)) } else { for _ in levels { try keys("escape") } }
            rest(0.1)
            XCTAssertNil(menu)
            XCTAssertEqual(top?.painter.hoverColored?.style.id, id, "\(path) \(opensSubmenu) \(clicks)")
        }
    }

    func testAnOpenMenuFollowsTheSystemTheme() throws {
        let wasDark = SystemTheme.isDark
        SystemTheme.isDark = false
        defer { SystemTheme.isDark = wasDark }
        try open(page(actions))
        openMenu()
        try keys("down", "down", "right")
        XCTAssertEqual(levels.count, 2)
        for dark in [true, false] {
            SystemTheme.isDark = dark
            Desktop.window.followSystemTheme()
            draw()
            XCTAssertEqual(menu?.presenter.style.dark, dark)
            XCTAssertEqual(levels.map { $0.content.screen?.type.palette.isDark }, [dark, dark])
        }
    }

    func testAnAwaitedMenuReturnsThePickOrNil() throws {
        try open("""
        Rect().fillWidth().fillHeight().onTap { let picked = await ui.menu([["title": "One", "id": "one"], "Two"]); emit("got", picked ?? "none") }
        """)
        click(spot)
        click(try middle(0, 1))
        click(spot)
        try keys("escape")
        XCTAssertNil(menu)
        XCTAssertEqual(delivered(), ["got 1", "got none"])
    }

    func testRestingOnARowOpensItsSubmenuAndLeavingClosesIt() throws {
        try open(page(actions))
        openMenu()
        move(to: try middle(0, 4))
        XCTAssertEqual(levels.count, 1)
        rest(0.25)
        XCTAssertEqual(titles(1), ["Hour", "Day"])
        XCTAssertGreaterThan(try box(1).midX, try box().maxX)
        move(to: try middle(0, 0))
        move(to: try middle(1, 1))
        rest(0.2)
        XCTAssertEqual(levels.count, 2)
        move(to: try middle(0, 0))
        rest(0.2)
        XCTAssertEqual(levels.count, 1)
        move(to: try middle(0, 4))
        rest(0.25)
        click(try middle(1, 1))
        XCTAssertEqual(delivered(), ["opened", "pick 1440", "closed"])
        openMenu()
        click(try middle(0, 4))
        XCTAssertEqual(delivered().suffix(3), ["opened", "pick mute", "closed"], "a row with an id and a submenu is picked by the pointer")
    }

    func testASubmenuWaitsForAPointerThatIsOnItsWayToIt() throws {
        for rightToLeft in [false, true] {
            try open(page("""
            [["title": "Mute", "items": ["Hour", "Day", "Week", "Month", "Year", "Ever"]], "Reply", "Pin", ["title": "Folder", "items": ["Work"]], "Delete"]
            """), rightToLeft: rightToLeft)
            click(CGPoint(x: rightToLeft ? 440 : 40, y: 30), button: 1)
            draw(after: 1)
            let start = try middle(0, 0), last = try middle(0, 3)
            func show() {
                move(to: start)
                rest(0.25)
                XCTAssertEqual(titles(1).first, "Hour")
            }
            show()
            let near = rightToLeft ? try box(1).maxX : try box(1).minX
            func pass(_ share: CGFloat) -> CGPoint { CGPoint(x: start.x + (near - start.x) * share, y: start.y + (last.y - start.y) * share) }
            for share in [0.35, 0.6, 0.8, 0.95] {
                move(to: pass(share))
                move(to: pass(share - 0.05))
                rest(0.15)
                XCTAssertEqual(titles(1).first, "Hour", "\(share)")
                XCTAssertEqual(levels[0].hovered, 0, "\(share)")
            }
            let day = try middle(1, 1)
            move(to: day)
            rest(0.4)
            XCTAssertEqual(levels.map(\.hovered), [nil, 1])

            show()
            move(to: pass(0.95))
            rest(0.7)
            XCTAssertEqual(titles(1), ["Work"], "a pointer that rests takes the row under it")

            show()
            move(to: CGPoint(x: start.x, y: last.y))
            XCTAssertEqual(levels[0].hovered, 3)
            rest(0.3)
            XCTAssertEqual(titles(1), ["Work"], "a pointer that goes down takes the row at once")
            try keys("escape", "escape")
            XCTAssertNil(menu)
        }
    }

    func testTheKeyboardWalksTheMenuAndItsSubmenu() throws {
        try open(page(actions))
        openMenu()
        try keys("down")
        XCTAssertEqual(selected(), [0])
        try keys("down")
        XCTAssertEqual(selected(), [4])
        try keys("right")
        XCTAssertEqual(selected(), [4, 0])
        try keys("left")
        XCTAssertEqual(selected(), [4])
        try keys("up", "up")
        XCTAssertEqual(selected(), [5])
        try keys("down", "down", "enter", "down", "enter")
        XCTAssertEqual(delivered(), ["opened", "pick 1440", "closed"])
        openMenu()
        try keys("up", "up", "right", "escape")
        XCTAssertEqual(selected(), [4])
        try keys("escape")
        XCTAssertNil(menu)
        XCTAssertEqual(delivered().suffix(2), ["opened", "closed"])
    }

    func testLettersSelectARowAndShortcutsPickOne() throws {
        try open(page("[\"Copy\", \"Copy Link\", [\"title\": \"Send\", \"id\": \"send\", \"key\": \"⌘S\"], [\"title\": \"Reply\", \"id\": \"reply\", \"key\": \"⌘R\", \"enabled\": false]]"))
        openMenu()
        for letter in ["c", "o", "p", "y"] { type(letter) }
        XCTAssertEqual(selected(), [0])
        type(" ")
        type("l")
        XCTAssertEqual(selected(), [1])
        try keys("r", modifiers: 18)
        rest(0.05)
        XCTAssertNotNil(menu)
        try keys("s", modifiers: 18)
        rest(0.05)
        XCTAssertNil(menu)
        XCTAssertEqual(delivered(), ["opened", "pick send", "closed"])
    }

    func testTextGoesToTheMenuAndNotToTheFieldUnderIt() throws {
        try open("""
        state text = ""
        on picked(id) { emit("pick", id) }
        VStack(spacing: 0) {
            TextField("Name", text: $text).id("name").frame(width: 200, height: 40)
            Rect().fillWidth().fillHeight().onMenu { ui.menu("picked", ["One", "Two"]) }
        }
        """)
        try tap("name")
        let session = try XCTUnwrap(top?.painter.field?.session)
        type("a", session: session)
        click(CGPoint(x: 200, y: 200), button: 1)
        XCTAssertTrue(try XCTUnwrap(Desktop.stage).takesPaste())
        typeText(4, session: session, text: "TEST123")
        type("t", session: session)
        XCTAssertEqual(top?.runtime.value(of: "text"), .string("a"))
        XCTAssertEqual(selected(), [1])
        try keys("backspace", "delete", "escape")
        XCTAssertNil(menu)
        type("b", session: session)
        XCTAssertEqual(top?.runtime.value(of: "text"), .string("ab"))
    }

    func testTheMenuStaysInsideTheWindowScrollsAndClosesWhenTheSizeChanges() throws {
        try open(page("map(range(40), i => \"Row \" + str(i))"))
        click(CGPoint(x: 470, y: 390), button: 1)
        let window = CGRect(origin: .zero, size: size)
        XCTAssertEqual(try box().intersection(window), try box())
        XCTAssertGreaterThan(try box().height, 300, "the menu may use the height of the window")
        try keys("up")
        rest(0.5)
        XCTAssertEqual(selected(), [39])
        XCTAssertTrue(try box().insetBy(dx: -1, dy: -1).contains(try place(0, "menu.39")))
        size.height = 300
        draw()
        XCTAssertNil(menu)
        XCTAssertEqual(delivered(), ["opened", "closed"])
    }

    func testAPressCanDragToAnItem() throws {
        try open("""
        on picked(id) { emit("pick", id) }
        Rect().fillWidth().fillHeight().tapOnPress().onTap { ui.menu("picked", ["One", "Two"]) }
        """)
        mouse(1, 40, 30, 0, 1, 0)
        draw()
        let row = try middle(0, 1)
        mouse(0, Float(row.x), Float(row.y), 1, 1, 0)
        mouse(2, Float(row.x), Float(row.y), 0, 1, 0)
        XCTAssertEqual(delivered(), ["pick 1"])
        XCTAssertNil(menu)
    }

    func testAnUpdateKeepsTheSelectedRowAndTheOpenSubmenuByID() throws {
        try open("""
        on picked(id) { emit("pick", id) }
        on key(name) { }
        on change(step) {
            ui.menuUpdate([["title": "New", "id": "new"], ["title": "Beta", "id": "b"], ["title": "Alpha", "id": "a", "items": step == 1 ? ["Hour", "Week"] : ["Never"]]])
        }
        Rect().fillWidth().fillHeight().onTap { ui.menu("picked", [["title": "A", "id": "a", "items": ["Hour", "Day"]], ["title": "B", "id": "b"]]) }
        """)
        click(spot)
        try keys("down", "right")
        XCTAssertEqual(selected(), [0, 0])
        let corner = try box().origin
        top?.send("change", [.int(1)])
        draw()
        XCTAssertEqual(titles(), ["New", "Beta", "Alpha"])
        XCTAssertEqual(titles(1), ["Hour", "Week"])
        XCTAssertEqual(selected(), [2, 0])
        XCTAssertEqual(try box().origin, corner)
        top?.send("change", [.int(2)])
        draw()
        XCTAssertEqual(titles(1), ["Never"])
        try keys("enter")
        XCTAssertEqual(delivered(), ["pick 0"])
        click(spot)
        try keys("down", "down")
        top?.send("change", [.int(1)])
        XCTAssertEqual(selected(), [1])
        try keys("enter")
        XCTAssertEqual(delivered(), ["pick 0", "pick b"])
    }

    func testAMenuBelongsToTheDocumentThatOpenedIt() throws {
        try write("card", "import ui\nmeta presentation = \"modal\"\nmeta width = 200\nmeta height = 100\non picked(id) { }\non change() { ui.menuUpdate([\"New\"]) }\nRect().fillWidth().fillHeight().onMenu { ui.menu(\"picked\", [\"One\"]) }.onTap { }.id(\"body\")")
        try open("on change() { ui.menuUpdate([\"Other\"]) }\nRect().fillWidth().fillHeight()")
        Desktop.layers.first?.opens = nil
        let home = try XCTUnwrap(page)
        try Desktop.show(Documents.sibling("card", state: [:], of: home), from: home)
        rest()
        click(try XCTUnwrap(top).tapPoint("body"), button: 1)
        XCTAssertEqual(titles(), ["One"])
        page?.send("change")
        XCTAssertEqual(titles(), ["One"])
        top?.send("change")
        XCTAssertEqual(titles(), ["New"])
        XCTAssertTrue(Desktop.close())
        XCTAssertNil(menu)
    }

    func testRowsWithoutAnIDSeparatorsAndEmptyParts() throws {
        try open(page("""
        [["separator": true], ["title": "More", "id": nil, "items": ["Inner"]], ["separator": true], ["separator": true], ["title": "Empty", "omitEmpty": true, "items": []], ["title": "Film", "media": "video"], ["title": "Last", "id": nil, "enabled": nil, "picks": nil], ["title": "Stays", "picks": false], ["separator": true]]
        """))
        openMenu()
        XCTAssertEqual(titles(), ["More", "", "Last", "Stays"])
        click(try middle(0, 3))
        XCTAssertNotNil(menu)
        click(try middle(0, 0))
        XCTAssertEqual(titles(1), ["Inner"])
        click(try middle(0, 2))
        XCTAssertEqual(delivered(), ["opened", "pick 6", "closed"])
    }

    func testLosingTheWindowFocusClosesTheMenu() throws {
        let active = Screen.isWindowActive
        defer { Screen.isWindowActive = active }
        var isActive = true
        Screen.isWindowActive = { isActive }
        try open(page("[\"One\"]"))
        openMenu()
        XCTAssertNotNil(menu)
        isActive = false
        draw()
        XCTAssertNil(menu)
        XCTAssertEqual(delivered(), ["opened", "closed"])
    }

    func testAControlWithTheFocusOpensTheMenuAtItsMiddleAndKeepsTheFocus() throws {
        try open("""
        on picked(id) { emit("pick", id) }
        ZStack(alignment: .topLeading) { Rect().frame(width: 60, height: 40).margin(leading: 20, top: 10).onTap { ui.menu("picked", ["One", "Two"]) }.id("more") }
        """)
        for name in ["space", "enter"] {
            if top?.focused == nil { try keys("tab") }
            try keys(name)
            XCTAssertEqual(try box().minX, 52, accuracy: 0.5)
            XCTAssertEqual(try box().minY, 30, accuracy: 0.5)
            try keys("down", "down", "enter")
            XCTAssertNil(menu)
            XCTAssertEqual(top?.focused?.style.id, "more")
        }
        XCTAssertEqual(delivered(), ["pick 1", "pick 1"])
    }

    func testAMenuEndsWhatThePageWasDoingAndTheWheelStaysInIt() throws {
        try open("""
        state value = 0
        VStack(spacing: 0) {
            Slider(value, min: 0, max: 100, lineWidth: 3).linear(["live": false]).frame(width: 400, height: 40).onChange { value = newValue }.onScrub { emit("scrub", phase) }
            ScrollView { Rect().frame(width: 400, height: 3000) }.id("list")
        }
        """)
        mouse(1, 100, 20, 0, 1, 0)
        mouse(0, 200, 20, 1, 0, 0)
        events = []
        XCTAssertNotNil(DocumentMenu.show((0..<60).map { .string("Row \($0)") }, from: try XCTUnwrap(page), .init(picked: { _ in })))
        XCTAssertEqual(events, ["scrub end"])
        draw(after: 1)
        mouse(0, 300, 20, 1, 0, 0)
        mouse(2, 300, 20, 0, 1, 0)
        XCTAssertEqual(events.filter { $0 != "scrub hover" }, ["scrub end"])
        let list = try XCTUnwrap(page?.element(withId: "list")), inside = try box()
        for x in [inside.midX, 460] { scroll(Float(x), 200, 0, -40, true) }
        draw()
        XCTAssertEqual(list.scrollOffset.y, 0)
        try keys("escape")
        draw(after: 1)
        scroll(300, 200, 0, -40, true)
        draw()
        XCTAssertEqual(list.scrollOffset.y, 40)
    }

    func testTheMenuLiesOverThePageUnderATitleBar() throws {
        hold(DesktopStage.frameInset, { _, _ in 37 }) { DesktopStage.frameInset = $0 }
        try open(page("[\"One\", \"Two\"]"))
        let p = CGPoint(x: 60, y: 120)
        click(p, button: 1)
        XCTAssertEqual(try box().minY, p.y, accuracy: 0.5)
        click(try middle(0, 1))
        XCTAssertEqual(delivered(), ["opened", "pick 1", "closed"])
        click(CGPoint(x: 60, y: 399), button: 1)
        XCTAssertEqual(try box().maxY, 380, accuracy: 0.5)
        try keys("escape")
        draw(after: 1)
        try open(page("[" + (0..<40).map { "\"Row \($0)\"" }.joined(separator: ", ") + "]"))
        click(p, button: 1)
        XCTAssertGreaterThanOrEqual(try box().minY, 37)
    }
}

final class DocumentMenuRowsTests: DocumentMenuCase {
    private func drag(_ from: CGPoint, _ to: CGPoint) {
        mouse(0, Float(from.x), Float(from.y), 0, 0, 0)
        mouse(1, Float(from.x), Float(from.y), 0, 1, 0)
        mouse(0, Float(to.x), Float(to.y), 1, 0, 0)
        mouse(2, Float(to.x), Float(to.y), 0, 1, 0)
        draw()
    }

    private func texts(_ level: Int = 0) -> [String] {
        var found: [String] = []
        levels[level].content.runtime.root.forEachDescendant { if $0.kind == .text { found.append($0.style.text) } }
        return found
    }

    func testASliderRowDragsSnapsAndSurvivesAnUpdate() throws {
        try open("""
        state rate = 1.0
        func rows(r) = [
            ["title": "Speed", "id": "rate", "slider": ["min": 0.2, "max": 2.5, "mid": 1.0, "value": r, "icon": "menu_speed"]],
            ["title": "1.0x", "follow": "x"], ["separator": true],
            ["title": "Normal", "id": "p1", "sliderPreset": 1.0], ["title": "Fast", "id": "p2", "sliderPreset": 2.0]
        ]
        on picked(id) { emit("pick", id) }
        on slid(id, v, final) { rate = v; emit("slide", id, round(v * 100), final); ui.menuUpdate(rows(v)) }
        Rect().fillWidth().fillHeight().onMenu { ui.menu("picked", rows(rate), "", ["slide": "slid"]) }
        """)
        openMenu()
        try keys("down")
        XCTAssertEqual(selected(), [3], "a slider and a text take no selection")
        let track = try place(0, "menu.slider.0"), y = track.midY
        func x(_ value: Double) -> CGFloat { track.minX + track.width * CGFloat((value - 0.2) / 2.3) }
        drag(CGPoint(x: x(1.6), y: y), CGPoint(x: track.maxX - 1, y: y))
        XCTAssertEqual(delivered().suffix(2), ["slide rate 250 false", "slide rate 250 true"])
        XCTAssertTrue(texts().contains("2.5x"))
        drag(CGPoint(x: x(2), y: y), CGPoint(x: x(1.03), y: y))
        XCTAssertEqual(delivered().last, "slide rate 100 true")
        XCTAssertNotNil(menu)
        click(try middle(0, 4))
        XCTAssertEqual(delivered().last, "pick p2")
    }

    func testASliderWithItsOwnEventInAnAwaitedMenu() throws {
        try open("""
        on rateChanged(v, final) { emit("rate", round(v * 100), final) }
        Rect().fillWidth().fillHeight().onTap {
            let picked = await ui.menu([["title": "Speed", "id": "s", "slider": ["min": 0, "max": 2, "value": 1, "onChange": "rateChanged"]], ["title": "1.0x", "follow": "x"], ["title": "Done", "id": "done"]])
            emit("done", picked ?? "none")
        }
        """)
        click(spot)
        let track = try place(0, "menu.slider.0")
        drag(CGPoint(x: track.maxX - 4, y: track.midY), CGPoint(x: track.maxX - 1, y: track.midY))
        XCTAssertEqual(delivered(), ["rate 200 false", "rate 200 true"])
        XCTAssertEqual(texts(), ["2.0x", "Done"])
        click(try middle(0, 2))
        XCTAssertEqual(delivered().last, "done done")
    }

    func testAStripPicksItsTile() throws {
        for rightToLeft in [false, true] {
            events = []
            try open("""
            on picked(id) { emit("pick", id) }
            Rect().fillWidth().fillHeight().onMenu {
                ui.menu("picked", [["strip": [["id": "like", "media": "emoji:like"], ["media": "emoji:love"], ["id": "wow", "label": "Wow", "icon": "menu_expand", "size": 30]]], ["separator": true], ["title": "Reply", "id": "reply"]])
            }
            """, rightToLeft: rightToLeft)
            click(CGPoint(x: 240, y: 30), button: 1)
            try keys("down")
            XCTAssertEqual(selected(), [2])
            let strip = try place(0, "menu.0"), first = rightToLeft ? strip.maxX - 17 : strip.minX + 17
            XCTAssertEqual(strip.height, 38, accuracy: 0.5)
            click(CGPoint(x: first, y: strip.midY))
            XCTAssertEqual(delivered(), ["pick like"])
        }
    }

    func testAHoverEventFiresAfterItsDelay() throws {
        try open("""
        on hovered(id) { emit("hover", id) }
        on picked(id) { }
        Rect().fillWidth().fillHeight().onMenu { ui.menu("picked", [["title": "Note", "id": "note", "hover": true], ["title": "Silent", "id": "silent"]], "hovered") }
        """)
        openMenu()
        move(to: try middle(0, 0))
        rest(0.2)
        move(to: try middle(0, 1))
        rest(0.5)
        XCTAssertEqual(delivered(), [])
        move(to: try middle(0, 0))
        rest(0.6)
        XCTAssertEqual(delivered(), ["hover note"])
    }

    func testAMenuHangsOnTheEdgeOfItsAnchor() throws {
        let source = """
        on picked(id) { emit("pick", id) }
        ZStack(alignment: .topLeading) {
            Image("").frame(width: 48, height: 37).padding(leading: 40, top: 10).margin(leading: 260, top: 20).id("edit")
            Rect().fillWidth().fillHeight().onMenu { ui.menu("picked", ["Add", "Edit"], "", ["trailingAnchor": "edit", "anchorX": 48, "anchorY": 37]) }
        }
        """
        try open(source)
        click(CGPoint(x: 40, y: 200), button: 1)
        XCTAssertEqual(try box().maxX, 348, accuracy: 0.6)
        XCTAssertEqual(try box().minY, 67, accuracy: 0.6)
        try open(source, rightToLeft: true)
        click(CGPoint(x: 440, y: 200), button: 1)
        XCTAssertEqual(try box().minX, 132, accuracy: 0.6)
        XCTAssertEqual(try box().minY, 67, accuracy: 0.6)
    }

    func testAListOfChoicesLiesOverItsControlWithTheCheckedRow() throws {
        try open("Rect().fillWidth().fillHeight()")
        let area = CGRect(x: 100, y: 150, width: 220, height: 26), stage = try XCTUnwrap(Desktop.stage), pane = LoomHostView(frame: area)
        stage.window.root.addSubview(pane)
        var picked: [Int?] = []
        for count in [3, 60] {
            let rows = (0..<count).map { Value.record(["id": .int($0), "title": .string("Choice \($0)"), "checked": .bool($0 == count - 2)]) }
            XCTAssertNotNil(DocumentMenu.show(rows, from: stage.screen, over: pane, at: .init(covering: area), .init(picked: { picked.append($0?.asInt) })))
            draw()
            XCTAssertEqual(selected(), [count - 2])
            XCTAssertTrue(CGRect(origin: .zero, size: size).contains(try box()))
            XCTAssertTrue(try box().insetBy(dx: -1, dy: -1).contains(try place(0, "menu.\(count - 2)")))
            guard count == 3 else { continue }
            XCTAssertEqual(try box().minX, area.minX, accuracy: 0.5)
            XCTAssertEqual(try box().width, area.width, accuracy: 0.5)
            XCTAssertEqual(try place(0, "menu.1").midY, area.midY, accuracy: 0.6)
            try keys("down", "enter")
        }
        pane.removeFromSuperview()
        rest(0.1)
        XCTAssertNil(menu, "a menu goes with the view that opened it")
        XCTAssertEqual(picked, [2, nil])
    }

    func testScrollingNearTheEndAsksForMoreRows() throws {
        try open("""
        state rows = 40
        func list(n) = map(range(n), i => ["title": "Row " + str(i), "id": i])
        on picked(id) { emit("pick", id) }
        on loadMore(target) { emit("more", target ?? "root"); if rows == 40 { rows = 60; ui.menuUpdate(list(60)) } }
        Rect().fillWidth().fillHeight().onMenu { ui.menu("picked", list(rows), "", ["more": "loadMore"]) }
        """)
        openMenu()
        let inside = CGPoint(x: try box().midX, y: try box().midY)
        scroll(Float(inside.x), Float(inside.y), 0, -40, true)
        draw()
        XCTAssertEqual(delivered(), [])
        scroll(Float(inside.x), Float(inside.y), 0, -2000, true)
        draw()
        XCTAssertEqual(delivered(), ["more root"])
        XCTAssertEqual(levels.first?.entries.count, 60)
        XCTAssertEqual(delivered(), ["more root"])
    }

    func testTitlesDetailsBadgesAndSpans() throws {
        let long = "This is a deliberately long menu item title that exceeds thirty characters"
        try open(page("[[\"title\": \"\(long)\", \"id\": \"a\"]]"))
        openMenu()
        let short = try box().width
        XCTAssertEqual(texts(), [String(long.prefix(27)) + "..."])
        try open(page("""
        [["title": "\(long)", "id": "full", "full": true], ["title": "Broken", "slider": ["min": 2, "max": 1]], ["title": "Account", "id": "sub", "subtitle": "Secondary info"],
         ["title": "Loading", "accessory": ["spinner": true, "width": 16, "height": 16]], ["title": "Unread", "accessory": ["text": "3"]], ["title": "\(long) \(long)", "wrap": 200],
         ["id": "rich", "spans": [["text": "Bold", "weight": "bold", "color": "accent"], ["text": " item"]]]]
        """))
        openMenu()
        XCTAssertEqual(titles(), [long, "Account", "Loading", "Unread", long + " " + long, "Bold item"])
        XCTAssertGreaterThan(try box().width, short)
        XCTAssertLessThanOrEqual(try box().maxX, size.width)
        XCTAssertGreaterThan(try place(0, "menu.1").height, try place(0, "menu.2").height)
        XCTAssertGreaterThan(try place(0, "menu.4").height, 60)
        XCTAssertTrue(texts().contains("3") && texts().contains("Secondary info"))
        click(try middle(0, 5))
        XCTAssertEqual(delivered().suffix(2), ["pick rich", "closed"])
    }

    func testAScreenReaderReadsTheMenuInsteadOfThePage() throws {
        try open("""
        on picked(id) { emit("pick", id) }
        on slid(id, v, final) { emit("slide", id, round(v * 100), final) }
        HStack { Text("Ann") }.onTap { }.onMenu {
            ui.menu("picked", ["Reply", ["title": "Delete", "enabled": false], ["separator": true], ["title": "More", "id": "more", "detail": "One", "key": "⌘M", "checked": true, "items": ["Mute"]],
                ["title": "Speed", "id": "rate", "slider": ["min": 0, "max": 2, "value": 1, "icon": "menu_speed"]], ["title": "Reactions", "header": true], ["strip": [["id": "like", "label": "Like", "media": "emoji:like"]]]], "", ["slide": "slid"])
        }
        """)
        let root = try XCTUnwrap(Desktop.screen)
        func nodes() -> [Access.Node] { root.accessNodes().filter { !$0.label.isEmpty } }
        func node(_ label: String) throws -> Access.Node { try XCTUnwrap(nodes().first { $0.label == label }, label) }
        func perform(_ label: String, _ action: Access.Action, _ value: Double = .nan) throws {
            let node = try node(label)
            (node.screen ?? root).perform(node, action, value: value, text: "")
            draw()
        }
        try perform("Ann", .menu)
        XCTAssertEqual(nodes().map(\.label), ["Reply", "Delete", "More", "Speed", "Reactions", "Like"])
        XCTAssertEqual(nodes().map(\.role), [.menuItem, .menuItem, .menuItem, .slider, .text, .button])
        XCTAssertEqual(nodes().map(\.enabled), [true, false, true, true, true, true])
        XCTAssertEqual(nodes().map(\.value), ["", "", "One", "1.0x", "", ""])
        XCTAssertEqual(try node("More").help, LoomKeyNames.label("⌘M"))
        XCTAssertEqual(try node("More").selected, true)
        XCTAssertEqual(nodes().filter(\.focused).map(\.label), [])
        try keys("down")
        XCTAssertEqual(nodes().filter(\.focused).map(\.label), ["Reply"])
        try perform("Speed", .increment)
        XCTAssertEqual(delivered(), ["slide rate 110 true"])
        XCTAssertEqual(try node("Speed").value, "1.1x")
        try perform("More", .menu)
        XCTAssertEqual(nodes().filter(\.focused).map(\.label), ["Mute"])
        try perform("Like", .press)
        XCTAssertNil(menu)
        XCTAssertEqual(delivered().last, "pick like")
        rest()
        XCTAssertEqual(nodes().map(\.label), ["Ann"])
    }
}
