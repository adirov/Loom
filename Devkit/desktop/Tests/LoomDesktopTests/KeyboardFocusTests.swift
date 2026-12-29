@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
import XCTest

final class KeyboardFocusTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 200, height: 100) }
    override var holdsClock: Bool { true }

    private func press(_ screen: Screen, _ keys: String..., step: Double = 0) -> [String] {
        events = []
        for key in keys {
            let parts = key.split(separator: "+").map(String.init)
            let modifiers: UInt32 = parts.count > 1 ? 1 : 0
            if screen.editing || !screen.takes(parts[parts.count - 1], modifiers: modifiers) { screen.key(parts[parts.count - 1], modifiers: modifiers) }
            time += step
            screen.frame(step == 0 ? size : screen.size, scale: 1, time: step == 0 ? 0 : time)
        }
        return events
    }

    private func focusedID(_ screen: Screen) -> String? { screen.focused?.style.id }

    func testTabVisitsControlsAndFieldsInDocumentOrder() throws {
        let screen = try open("""
        state on = false
        VStack(spacing: 0) {
            Button("One") { }.id("button")
            Text("Plain").id("plain")
            TextField("Name").id("field")
            HStack { Text("Row").onTap { }.id("inner") }.onTap { }.id("row")
            Text("Off").onTap { }.disabled(true).id("off")
            Text("Skipped").onTap { }.focusable(false).id("skipped")
            Text("Hidden").onTap { }.hidden(true).id("hidden")
            Toggle(isOn: $on).id("toggle")
        }
        """)
        var visited: [String?] = []
        for _ in 0..<6 {
            _ = press(screen, "tab")
            visited.append(screen.editing ? "field" : focusedID(screen))
        }
        XCTAssertEqual(visited, ["button", "field", "row", "inner", "toggle", "button"])
        _ = press(screen, "shift+tab")
        XCTAssertEqual(focusedID(screen), "toggle")
        _ = press(screen, "shift+tab", "shift+tab", "shift+tab")
        XCTAssertTrue(screen.editing)
        XCTAssertNil(screen.focused)
    }

    func testSpaceAndReturnActivateTheFocusedControl() throws {
        let screen = try open("""
        state on = false
        VStack(spacing: 0) {
            Button("Save") { emit("save") }
            Toggle(isOn: $on).onChange { emit("switch", newValue) }
            Rect().frame(width: 40, height: 20).onTap { emit("tap", x, y, count(modifiers)) }
        }
        on key(name) { emit("key", name) }
        """)
        XCTAssertEqual(press(screen, "space"), ["key space"])
        XCTAssertEqual(press(screen, "tab", "space", "enter"), ["save", "save"])
        XCTAssertEqual(press(screen, "tab", "space", "space"), ["switch true", "switch false"])
        XCTAssertEqual(press(screen, "tab", "enter"), ["tap 20 10 0"])
        XCTAssertEqual(press(screen, "escape"), [])
        XCTAssertNil(screen.focused)
        XCTAssertEqual(press(screen, "escape", "enter"), ["key escape", "key return"])
    }

    func testBusyAndDisabledControlsIgnoreTheKeyboard() throws {
        for modifier in ["busy", "disabled"] {
            let screen = try open("""
            state off = false
            Button("Save") { emit("save") }.\(modifier)(off)
            """)
            XCTAssertEqual(press(screen, "tab", "space"), ["save"])
            screen.change(0) { $0.set("off", .bool(true)) }
            screen.frame(size, scale: 1, time: 0)
            XCTAssertEqual(press(screen, "space", "enter"), [], modifier)
        }
    }

    func testReturnAndSpaceTapTheFocusedSlider() throws {
        let sliders = ["Slider(value: $level, min: 0, max: 1)", "StepSlider(value: 1, steps: [\"S\", \"M\", \"L\"]).onChange { }"]
        for slider in sliders {
            let screen = try open("state level = 0.5\n\(slider).frame(width: 100, height: 40).onTap { emit(\"tap\") }")
            XCTAssertEqual(press(screen, "tab"), [], slider)
            XCTAssertEqual(press(screen, "enter", "space"), ["tap", "tap"], slider)
            let disabled = try open("state level = 0.5\n\(slider).frame(width: 100, height: 40).onTap { emit(\"tap\") }.disabled(true)")
            XCTAssertEqual(press(disabled, "tab", "enter").filter { $0 == "tap" }, [], slider)
        }
    }

    func testArrowsMoveTheFocusedSlider() throws {
        let screen = try open("""
        state volume = 50
        state size = 1
        VStack(spacing: 0) {
            Slider(value: $volume, min: 0, max: 100).onChange { emit("volume", newValue) }
            StepSlider(value: size, steps: ["S", "M", "L"]).onChange { size = newValue; emit("size", newValue) }
        }
        on key(name) { emit("key", name) }
        """)
        XCTAssertEqual(press(screen, "tab", "right", "left", "left", "up"), ["volume 55", "volume 50", "volume 45", "key up"])
        XCTAssertEqual(press(screen, "tab", "right", "right", "left"), ["size 2", "size 1"])
    }

    func testTheFocusRingFollowsTheControlAndStaysInItsScrollView() throws {
        let screen = try open("""
        ScrollView { VStack(spacing: 0) {
            Rect().frame(width: 100, height: 40).cornerRadius(6).onTap { }.id("first")
            Rect().frame(width: 100, height: 400)
            Rect().frame(width: 100, height: 40).onTap { }.id("last")
        } }.frame(width: 200, height: 100)
        """)
        XCTAssertNil(screen.focusRing)
        _ = press(screen, "tab")
        let first = try XCTUnwrap(screen.focusRing)
        XCTAssertEqual(first.frame.height, 46)
        XCTAssertEqual(first.frame.width, 106)
        XCTAssertEqual(first.radius, 9)
        _ = press(screen, "tab")
        XCTAssertEqual(focusedID(screen), "last")
        XCTAssertEqual(try XCTUnwrap(screen.focusRing).frame.maxY, 103)
        screen.scroll(CGPoint(x: 50, y: 50), dx: 0, dy: 300, precise: false)
        XCTAssertNil(screen.focusRing)
        XCTAssertEqual(focusedID(screen), "last")
    }

    func testAClickAndARemovedControlEndTheFocus() throws {
        let screen = try open("""
        state shown = true
        VStack(spacing: 0) {
            Rect().frame(width: 200, height: 50).onTap { }
            if shown { Rect().frame(width: 200, height: 50).onTap { }.id("gone") }
        }
        """)
        _ = press(screen, "tab")
        XCTAssertNotNil(screen.focused)
        screen.click(CGPoint(x: 100, y: 25))
        XCTAssertNil(screen.focused)
        _ = press(screen, "tab", "tab")
        XCTAssertEqual(focusedID(screen), "gone")
        screen.change(0) { $0.set("shown", .bool(false)) }
        screen.frame(size, scale: 1, time: 0)
        XCTAssertNil(screen.focused)
    }

    func testTabStaysOnTheSelectedPage() throws {
        let screen = try open("""
        state page = 0
        Pager(selection: $page) {
            Rect().fillWidth().fillHeight().onTap { }.id("first")
            Rect().fillWidth().fillHeight().onTap { }.id("second")
        }.frame(width: 200, height: 100)
        """)
        _ = press(screen, "tab", "tab")
        XCTAssertEqual(focusedID(screen), "first")
        screen.change(0) { $0.set("page", .int(1)) }
        screen.frame(size, scale: 1, time: 1)
        XCTAssertNil(screen.focused)
        _ = press(screen, "tab")
        XCTAssertEqual(focusedID(screen), "second")
    }

    private func scrollOffset(_ screen: Screen) -> CGFloat {
        var found: CGFloat = -1
        screen.change(0) { runtime in
            if runtime.root.kind == .scroll { found = runtime.root.scrollOffset.y }
            runtime.root.forEachDescendant { if $0.kind == .scroll { found = $0.scrollOffset.y } }
        }
        return found
    }

    func testSpaceScrollsAPageWithoutAFocusedControl() throws {
        let screen = try open("""
        ScrollView { VStack(spacing: 0) { Rect().frame(width: 100, height: 40).id("top"); Rect().frame(width: 100, height: 600) } }.frame(width: 200, height: 100)
        """)
        let offset = { self.scrollOffset(screen) }
        var time = 0.0
        func settle() {
            for _ in 0..<2 {
                time += 1
                screen.frame(size, scale: 1, time: time)
            }
        }
        _ = press(screen, "space")
        settle()
        XCTAssertEqual(offset(), 76)
        _ = press(screen, "shift+space")
        settle()
        XCTAssertEqual(offset(), 0)
    }

    func testTabStopsAtAColorPickerWithAHandlerAsOnTheMac() throws {
        let screen = try open("""
        state tint = "#ff0000"
        VStack(spacing: 0) {
            ColorPicker(color: tint).frame(width: 100, height: 40).id("plain")
            ColorPicker(color: tint).frame(width: 100, height: 40).onTap { emit("tap") }.id("tapped")
        }
        """)
        _ = press(screen, "tab")
        XCTAssertEqual(focusedID(screen), "tapped")
        XCTAssertEqual(press(screen, "space"), ["tap"])
    }

    func testTheFocusedControlIsBroughtIntoSightWithTheMarginOfTheMac() throws {
        let screen = try open("""
        ScrollView { VStack(spacing: 0) { for i in range(10) { Rect().frame(width: 100, height: 40).onTap { } } } }.frame(width: 200, height: 100)
        """)
        let offset = { self.scrollOffset(screen) }
        _ = press(screen, "tab", "tab")
        XCTAssertEqual(offset(), 0)
        _ = press(screen, "tab")
        XCTAssertEqual(offset(), 28)
        _ = press(screen, "tab", "tab", "tab")
        XCTAssertEqual(offset(), 148)
        _ = press(screen, "shift+tab", "shift+tab")
        XCTAssertEqual(offset(), 112)
    }

    func testAScreenReaderSeesTheFocusedControl() throws {
        let screen = try open("VStack { Button(\"One\") { }; Button(\"Two\") { } }")
        _ = press(screen, "tab", "tab")
        XCTAssertEqual(screen.accessNodes().filter(\.focused).map(\.label), ["Two"])
    }

    func testAScreenReaderHearsAndPressesTheFocusedControlInsideARow() throws {
        let screen = try open("""
        state on = true
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                Text("Anna")
                Button("Accept") { emit("accept") }
                Text("Decline").onTap { emit("decline") }
                Toggle(isOn: $on)
                TextField("Note")
                Text("Hold").onLongPress { emit("hold") }
                Text("Hidden").accessibility(role: "none").onTap { }
            }.onTap { emit("row") }
            Button("Last") { }
        }
        """)
        func heard(among labels: [String]) throws -> Access.Node {
            _ = press(screen, "tab")
            let nodes = screen.accessNodes(), focused = nodes.filter(\.focused)
            XCTAssertEqual(nodes.map(\.label), labels)
            XCTAssertEqual(focused.count, 1)
            return try XCTUnwrap(focused.first)
        }
        let row = try heard(among: ["Anna", "Last"])
        XCTAssertEqual(row.label, "Anna")
        for (label, role, event) in [("Accept", Access.Role.button, "accept"), ("Decline", .button, "decline"), ("Anna", .toggle, nil), ("Note", .field, nil), ("Hold", .text, nil)] as [(String, Access.Role, String?)] {
            let control = try heard(among: ["Anna", label, "Last"])
            XCTAssertEqual(control.label, label)
            XCTAssertEqual(control.role, role)
            XCTAssertNotEqual(control.id, row.id)
            events = []
            screen.perform(control, .press, value: .nan, text: "")
            XCTAssertEqual(events, event.map { [$0] } ?? [])
        }
        XCTAssertEqual(screen.runtime.value(of: "on"), .bool(false))
        XCTAssertEqual(try heard(among: ["Anna", "Last"]).label, "Last")
        XCTAssertEqual(try heard(among: ["Anna", "Last"]).id, row.id)
    }

    func testAScreenReaderHearsTheSelectedSegment() throws {
        let screen = try open("""
        state tab = 1
        Segments(titles: ["All", "Missed", "Outgoing"], selected: tab).frame(width: 200, height: 40)
        """)
        func heard() -> [String] { screen.accessNodes().filter(\.focused).map(\.label) }
        XCTAssertEqual(heard(), [])
        _ = press(screen, "tab")
        XCTAssertEqual(heard(), ["Missed"])
        screen.change(0) { $0.set("tab", .int(-1)) }
        screen.frame(size, scale: 1, time: 1)
        XCTAssertEqual(heard(), ["All"])
    }

    func testAnInputMethodMovesBetweenFieldsInsideATappableView() throws {
        let screen = try open("""
        VStack(spacing: 0) {
            Button("Before") { }
            VStack(spacing: 0) { TextField("First").id("first"); TextField("Second").id("second") }.onTap { }
        }
        """)
        XCTAssertTrue(screen.hasMultipleFields)
        var session: UInt64 = 0, id: String?
        screen.onFieldSync = { field, _ in (session, id) = (field?.editor.sessionID ?? 0, field?.element?.style.id) }
        XCTAssertTrue(screen.focus(on: "first"))
        for (action, expected) in [(UInt32(5), "second"), (5, "first"), (7, "second")] {
            XCTAssertTrue(screen.imePerformAction(action, session: session))
            XCTAssertEqual(id, expected)
        }
    }

    func testGlassControlsTakeTheSameKeys() throws {
        hold(GlassSetting.requested, .gpui) { GlassSetting.requested = $0 }
        hold(GlassSetting.supported, { true }) { GlassSetting.supported = $0 }
        let size = CGSize(width: 400, height: 300)
        let screen = try make("""
        state on = false
        state step = 0
        state tab = 1
        VStack(spacing: 10) {
            Toggle(isOn: $on).onChange { emit("switch", newValue) }.id("toggle")
            StepSlider(value: step, steps: ["S", "M", "L"]).frame(width: 200).onChange { step = newValue; emit("step", newValue) }.id("step")
            Segments(titles: ["One", "Two", "Three"], binding: $tab, glassSize: "xl").onTap { emit("tab", tab) }.id("tabs")
            ZStack {}.frame(width: 80, height: 40).glass(radius: 20, interactive: true).onTap { emit("glass") }.id("glass")
        }.frame(width: 400, height: 300)
        """, size: size)
        var sent = 0
        screen.painter.glass.send = { _ in sent += 1; return true }
        screen.painter.glassLabels.rasterize = { text, _, _, _ in GlassLabel(advance: Double(text.count) * 7) }
        screen.frame(size, scale: 1, time: 0)
        func lenses() -> LoomRustReader? { screen.hostedPage?.observe([.string("glassSegments"), .string("tabs")]) }
        var rendered = lenses()
        XCTAssertGreaterThan(screen.drawsRustPage ? try XCTUnwrap(rendered?.count()) : sent, 0)
        XCTAssertEqual(press(screen, "tab", "space", "enter", step: 1), ["switch true", "switch false"])
        XCTAssertEqual(press(screen, "tab", "right", "right", "left", step: 1), ["step 1", "step 2", "step 1"])
        XCTAssertEqual(press(screen, "tab", "space", "right", step: 1), ["tab 2"])
        let tabs = try XCTUnwrap(screen.focused)
        rendered = lenses()
        XCTAssertTrue(screen.drawsRustPage ? rendered?.count() != nil && rendered?.byte() == 1 : screen.painter.glassControl(tabs) != nil)
        XCTAssertEqual(screen.accessNodes().filter(\.focused).map(\.label), ["Three"])
        let ring = try XCTUnwrap(screen.focusRing).frame, control = screen.window(tabs).bounds(CGRect(origin: .zero, size: tabs.frame.size))
        XCTAssertEqual(ring, control.insetBy(dx: -3, dy: -3))
        XCTAssertEqual(press(screen, "tab", "space", step: 1), ["glass"])
        XCTAssertNil(screen.glassPull)
        XCTAssertTrue(screen.painter.swells.isEmpty)
        let segment = CGPoint(x: control.midX, y: control.midY)
        screen.down(segment, button: 0, clicks: 1, modifiers: 0)
        XCTAssertTrue(screen.drawsRustPage ? screen.hostedPage?.observe([.string("segmentInteraction"), .string("tabs")])?.firstFlag == true : screen.segmenting != nil)
        XCTAssertNil(screen.focused)
        screen.up(segment, button: 0, clicks: 1, modifiers: 0)
    }

    private func run(_ source: String, _ keys: String...) throws -> Screen {
        let screen = try make(source, size: size)
        _ = try pictureData(screen, keys.flatMap { ["--key", $0] })
        return screen
    }

    private let menuRows = """
    VStack(spacing: 0) {
        ZStack { Button("One") { emit("press") }.frame(width: 80, height: 40).id("one") }.frame(width: 200, height: 40).onMenu { emit("row", x, y, rootX, rootY) }
        Button("Two") { emit("press") }.frame(width: 200, height: 60).id("two").onMenu { emit("two", x, y, rootX, rootY) }
    }
    """

    func testTheMenuKeyOpensTheMenuAtTheFocusedControl() throws {
        for key in LoomSystem.current == .mac ? ["menu"] : ["menu", "shift-f10"] {
            events = []
            let screen = try run(menuRows, key, "tab", key, "tab", key)
            XCTAssertEqual(events, ["row 100 20 100 20", "two 100 30 100 70"], key)
            XCTAssertEqual(focusedID(screen), "two")
        }
    }

    private let nameField = "state name = \"one two\"\nVStack { TextField(\"Name\", text: $name).id(\"name\").frame(width: 180, height: 30) }"

    func testTheMenuKeyOpensTheEditMenuAndKeepsTheSelection() throws {
        let screen = try run(nameField, "tab", "home", "shift+right", "shift+right", "menu")
        XCTAssertEqual(screen.painter.field?.edit.selected, "on")
        XCTAssertEqual(screen.openMenu?.enabled, [.cut, .copy, .paste, .delete, .selectAll])
    }

    func testAnInputMethodThatMarksAWordAgainLeavesTheEditMenuOpen() throws {
        let screen = try run(nameField, "tab", "home", "menu"), session = try XCTUnwrap(screen.painter.field?.session)
        for (kind, range, text, isOpen) in [(2, nil, "", true), (1, 0..<3, "one", true), (1, 0..<3, "ones", false)] as [(UInt32, Range<Int>?, String, Bool)] {
            screen.edit(kind, session: session, range: range, text: text, selected: nil)
            XCTAssertEqual(screen.openMenu != nil, isOpen, text)
        }
        XCTAssertEqual(screen.painter.field?.edit.text, "ones two")
    }

    func testCopyFromTheEditMenuTakesTheSelectedWordThatAnInputMethodMarksMeanwhile() throws {
        var copies: [String] = []
        hold(Screen.copy, { text in
            copies.append(text)
            return true
        }) { Screen.copy = $0 }
        for selected in [nil, 0..<3] as [Range<Int>?] {
            let screen = try run(nameField, "tab", "home", "shift+right", "shift+right", "shift+right", "menu"), session = try XCTUnwrap(screen.painter.field?.session)
            screen.edit(1, session: session, range: 0..<3, text: "one", selected: selected)
            XCTAssertEqual(screen.painter.field?.edit.marked, 0..<3)
            screen.choose(.copy)
            XCTAssertEqual(copies.popLast(), "one")
            XCTAssertNil(screen.openMenu)
            XCTAssertEqual(screen.painter.field?.edit.text, "one two")
        }
    }

    private func menuKey(_ screen: Screen, held: Bool = false) throws {
        Desktop.screen = screen
        key(0, UInt32(try XCTUnwrap(Screen.keys.firstIndex(of: "menu"))), held ? 32 : 0)
    }

    func testTheMenuKeyOpensNothingWhileHeldOrWithoutAMenu() throws {
        let screen = try open(menuRows)
        try menuKey(screen)
        _ = press(screen, "tab")
        try menuKey(screen, held: true)
        XCTAssertEqual(events, [])
        try menuKey(screen)
        XCTAssertEqual(events, ["row 100 20 100 20"])
        let off = try open("ZStack { Button(\"One\") { }.frame(width: 80, height: 40) }.frame(width: 200, height: 100).disabled(true).onMenu { emit(\"off\") }")
        _ = press(off, "tab")
        try menuKey(off)
        XCTAssertEqual(events, [])
    }

    func testAnOpenMenuOfAnEmbeddedScreenTakesTheKeysBeforeItsFocusedControl() throws {
        prepareDesktopText()
        var copied: [String] = []
        let copy = Screen.copy
        defer { Screen.copy = copy }
        Screen.copy = {
            copied.append($0)
            return true
        }
        let window = try open("Media(\"screen:child\").fillWidth().fillHeight()")
        let child = try open("ZStack(alignment: .topLeading) { VStack(spacing: 0, alignment: .leading) { Button(\"Press\") { emit(\"pressed\") }.id(\"button\").frame(width: 200, height: 40); Text(\"Copyable\").onLink { }.id(\"text\") } }.fillWidth().fillHeight()")
        window.embedded = { $0 == "screen:child" ? child : nil }
        window.frame(size, scale: 1, time: 0)
        _ = press(child, "tab")
        XCTAssertEqual(focusedID(child), "button")
        let text = try XCTUnwrap(child.hit(CGPoint(x: 10, y: 45)) { $0.style.id == "text" }?.element)
        let point = CGPoint(x: text.frame.minX + 10, y: text.frame.midY)
        for key in ["enter", "space"] {
            window.down(point, button: 1, clicks: 1, modifiers: 0)
            XCTAssertNotNil(child.openMenu)
            XCTAssertEqual(press(window, key), [], key)
            XCTAssertNotNil(child.openMenu, key)
            XCTAssertEqual(press(window, "escape"), [])
            XCTAssertNil(child.openMenu, key)
            XCTAssertEqual(focusedID(child), "button", key)
        }
        window.down(point, button: 1, clicks: 1, modifiers: 0)
        XCTAssertEqual(press(window, "down", "enter"), [])
        XCTAssertEqual(copied, ["Copyable"])
        XCTAssertNil(child.openMenu)
        XCTAssertEqual(press(window, "enter"), ["pressed"])
    }

    func testTheEditMenuOpensUnderTheCaretInAnEmbeddedScreenToo() throws {
        prepareDesktopText()
        let size = CGSize(width: 400, height: 600)
        let window = try open("VStack(spacing: 0) { Rect().frame(width: 400, height: 20); Media(\"screen:child\").fillWidth().fillHeight() }", size: size)
        let child = try open(nameField, size: size)
        window.embedded = { $0 == "screen:child" ? child : nil }
        window.frame(size, scale: 1, time: 0)
        XCTAssertTrue(child.focus(on: "name"))
        child.key("home", modifiers: 0)
        for _ in 0..<3 { child.key("right", modifiers: 0) }
        try menuKey(window)
        XCTAssertNil(window.openMenu)
        let menu = try XCTUnwrap(child.openMenu), session = try XCTUnwrap(child.painter.field?.session)
        let caret = try XCTUnwrap(child.caret(session, 3..<3))
        XCTAssertGreaterThan(caret.minX, 130)
        XCTAssertEqual(menu.frame.minX, caret.minX, accuracy: 0.01)
        XCTAssertEqual(menu.frame.minY, caret.maxY, accuracy: 0.01)
        child.key("down", modifiers: 0)
        let selected = try XCTUnwrap(child.openMenu?.selected)
        try menuKey(window)
        XCTAssertEqual(child.openMenu?.selected, selected)
    }

    func testTabMovesBetweenControlsAndATimePicker() throws {
        let screen = try open("""
        VStack(spacing: 0) {
            Button("One") { }.id("button")
            TimePicker(time: ["hours": 9, "minutes": 5]).frame(width: 120, height: 30).id("time").onChange { emit("time", newValue.hours) }
        }
        """)
        _ = press(screen, "tab")
        XCTAssertEqual(focusedID(screen), "button")
        _ = press(screen, "tab")
        XCTAssertNil(screen.focused)
        XCTAssertTrue(screen.editing)
        events = []
        screen.type("1")
        XCTAssertEqual(events, ["time 1"])
        _ = press(screen, "escape")
        XCTAssertFalse(screen.editing)
        XCTAssertNil(screen.focusRing)
    }

    func testTabLeavesATimePickerAfterItsLastPartAndBeforeItsFirst() throws {
        let screen = try open("""
        VStack(spacing: 0) {
            Button("One") { }.id("before")
            TimePicker(time: ["hours": 9, "minutes": 5]).frame(width: 120, height: 30).onChange { emit("time", newValue.hours, newValue.minutes) }
            Button("Two") { }.id("after")
        }
        """)
        _ = press(screen, "tab", "tab", "tab")
        XCTAssertTrue(screen.editing)
        events = []
        screen.type("1")
        XCTAssertEqual(events, ["time 9 1"])
        _ = press(screen, "tab")
        XCTAssertFalse(screen.editing)
        XCTAssertEqual(focusedID(screen), "after")
        _ = press(screen, "shift+tab")
        XCTAssertTrue(screen.editing)
        _ = press(screen, "shift+tab")
        XCTAssertFalse(screen.editing)
        XCTAssertEqual(focusedID(screen), "before")
    }

    func testLeftAndRightChooseASegmentAndStopAtTheEnds() throws {
        for rightToLeft in [false, true] {
            let screen = try open("""
            state tab = 0
            Segments(titles: ["One", "Two", "Three"], binding: $tab).onChange { emit("pick", newValue) }
            on key(name) { emit("shortcut", name) }
            """, rightToLeft: rightToLeft)
            let forward = rightToLeft ? "left" : "right", back = rightToLeft ? "right" : "left"
            XCTAssertEqual(press(screen, "tab", back), [], "\(rightToLeft)")
            XCTAssertEqual(press(screen, forward, forward, forward), ["pick 1", "pick 2"], "\(rightToLeft)")
            XCTAssertEqual(press(screen, back), ["pick 1"], "\(rightToLeft)")
            XCTAssertEqual(press(screen, "up"), ["shortcut up"])
        }
    }

    func testABusyOrDisabledSegmentsKeepsItsChoice() throws {
        let screen = try open("""
        state on = true
        state tab = 0
        Segments(titles: ["One", "Two"], binding: $tab).busy(on).onChange { emit("pick", newValue) }
        """)
        XCTAssertEqual(press(screen, "tab", "right"), [])
    }
}
