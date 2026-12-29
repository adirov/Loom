@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
#if LOOM_PLATFORM_SERVICES
import PlatformServices
#endif
import XCTest

final class KeyTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 200, height: 100) }

    override func tearDown() { (Desktop.screen, Desktop.leave) = (nil, nil) }

    private func show(_ screen: Screen, embedding children: [String: Screen]) -> Screen {
        screen.hear { name, args in self.events.append(([name] + args.map(\.text)).joined(separator: " ")) }
        screen.frame(size, scale: 1, time: 0)
        Desktop.screen = screen
        if !children.isEmpty {
            screen.embedded = { children[$0] }
            screen.frame(size, scale: 1, time: 0)
        }
        return screen
    }

    private func open(_ source: String, embedding children: [String: Screen] = [:]) throws -> Screen {
        show(try make(source), embedding: children)
    }

    private func openWithPass(_ source: String, embedding children: [String: Screen] = [:]) throws -> Screen {
        let folder = try temporaryFolder()
        let library = #"""
        [{"name":"ui","summary":"","functions":[{"name":"pass","summary":"","kind":"action","access":"user"}, {"name":"unfocus","summary":"","kind":"action","access":"user"},
        {"name":"focus","summary":"","kind":"action","access":"user","parameters":["id","selectAll"],"parameterTypes":["string","bool"],"optional":1}]}]
        """#
        for (name, text) in ["screen.loom": "import ui\n" + source, "prelude.loom": "", "TelegramLibraries.json": library] {
            try Data(text.utf8).write(to: folder.appendingPathComponent(name))
        }
        return show(try Screen(Options([folder.appendingPathComponent("screen.loom").path, "--prelude", folder.appendingPathComponent("prelude.loom").path])), embedding: children)
    }

    private func frame(_ screen: Screen, after seconds: Double) {
        time += seconds
        screen.frame(size, scale: 1, time: time)
    }

    private func settle(_ screen: Screen) {
        frame(screen, after: 1)
        frame(screen, after: 1)
    }

    private func press(_ name: String, modifiers: UInt32 = 0) throws -> [String] {
        events = []
        key(0, UInt32(try XCTUnwrap(Screen.keys.firstIndex(of: name), name)), modifiers)
        return events
    }

    func testADocumentGetsKeysByTheirDocumentedNames() throws {
        _ = try open("""
        on key(name, modifiers, repeated) { emit("got", name, join(modifiers, "+"), repeated) }
        Rect().frame(width: 200, height: 100)
        """)
        let names = ["left", "right", "up", "down", "escape", "home", "end", "space"].map { ($0, $0) }
            + [("pageup", "pageUp"), ("pagedown", "pageDown"), ("enter", "return"), ("backspace", "delete"), ("delete", "forwardDelete")]
        for (name, documented) in names { XCTAssertEqual(try press(name), ["got \(documented)  false"]) }
        XCTAssertEqual(try press("down", modifiers: 3), ["got down shift+ctrl false"])
        XCTAssertEqual(try press("down", modifiers: 32), ["got down  true"])
        XCTAssertEqual(try press("tab"), [])
    }

    func testShortcutsReachTheDocumentByTheirDocumentedNames() throws {
        _ = try open("""
        on key(name, modifiers, repeated) { emit("got", name, join(modifiers, "+"), repeated) }
        Rect().frame(width: 200, height: 100)
        """)
        let names = [("f", "search"), ("r", "cmdR"), ("t", "cmdT"), ("j", "j"), ("c", "c")] + (0...9).map { ("\($0)", "cmd\($0)") }
        for (name, documented) in names { XCTAssertEqual(try press(name, modifiers: 18), ["got \(documented) ctrl false"]) }
        for (index, sign) in #"',-./;=[\]`"#.map(String.init).enumerated() {
            XCTAssertEqual(Screen.keys.firstIndex(of: sign), 50 + index)
            XCTAssertEqual(try press(sign, modifiers: 18) + press(sign, modifiers: 19), [])
        }
        XCTAssertEqual(try press("f", modifiers: 19), ["got f shift+ctrl false"])
        XCTAssertEqual(try press("1", modifiers: 50), ["got cmd1 ctrl true"])
        for modifiers: UInt32 in [0, 1, 4, 22, 26] { XCTAssertEqual(try press("f", modifiers: modifiers), []) }
    }

    func testAPassedShortcutArrivesAsItsLetter() throws {
        _ = try openWithPass("""
        on key(name, modifiers) { emit("got", name, join(modifiers, "+")); ui.pass() }
        Rect().frame(width: 200, height: 100)
        """)
        XCTAssertEqual(try press("f", modifiers: 18), ["got search ctrl", "got f ctrl"])
        XCTAssertEqual(try press("7", modifiers: 18), ["got cmd7 ctrl", "got 7 ctrl"])
        XCTAssertEqual(try press("l", modifiers: 18), ["got l ctrl"])
    }

    func testAFocusedFieldKeepsItsEditingShortcutsAndGivesAwayTheOthers() throws {
        let copy = Screen.copy
        defer { Screen.copy = copy }
        var copied: [String] = []
        Screen.copy = { copied.append($0); return true }
        let screen = try openWithPass("""
        on fieldKey(name, id) { emit("field", name, id); ui.pass() }
        on key(name) { emit("key", name) }
        \(form)
        """)
        XCTAssertTrue(screen.focus(on: "first"))
        screen.type("ab")
        XCTAssertEqual(try press("a", modifiers: 18) + press("x", modifiers: 18), [])
        XCTAssertEqual(copied, ["ab"])
        XCTAssertEqual(screen.runtime.value(of: "first")?.asString, "")
        XCTAssertEqual(try press("z", modifiers: 18), [])
        XCTAssertEqual(screen.runtime.value(of: "first")?.asString, "ab")
        XCTAssertEqual(try press("f", modifiers: 18), ["field search first", "key search"])
        XCTAssertEqual(try press("b", modifiers: 18), ["field b first", "key b"])
        XCTAssertEqual(screen.runtime.value(of: "first")?.asString, "ab")
        XCTAssertTrue(screen.editing)
    }

    func testAFieldKeyHandlerSeesTheKeysOfAnEntryFirst() throws {
        let screen = try openWithPass("""
        on fieldKey(name, id, send, modifiers) { if name == "up" || name == "tab" { emit("field", id, name) } else { ui.pass() } }
        KeyEntry(text: "12", selection: [2, 2]).frame(width: 100, height: 40).id("entry").onChange { emit("entry", newValue.name) }
        """)
        XCTAssertTrue(screen.focus(on: "entry"))
        XCTAssertEqual(try press("up", modifiers: 1), ["field entry up"])
        XCTAssertEqual(try press("tab"), ["field entry tab"])
        XCTAssertEqual(try press("left"), ["entry left"])
        XCTAssertTrue(screen.editing)
    }

    func testAShortcutLeavesMarkedTextAlone() throws {
        let screen = try openWithPass("on fieldKey(name) { emit(\"field\", name) }\n\(form)")
        var field: Field?
        screen.onFieldSync = { current, _ in field = current }
        XCTAssertTrue(screen.focus(on: "first"))
        screen.edit(1, session: UInt32(try XCTUnwrap(field).editor.sessionID), range: nil, text: "に", selected: nil)
        XCTAssertEqual(try press("f", modifiers: 18), [])
        XCTAssertNotNil(field?.edit.marked)
    }

    func testTabReachesADocumentThatCanPassIt() throws {
        let screen = try openWithPass("""
        state taken = true
        on key(name, modifiers) { if name == "tab" && taken { taken = false; emit("tab", join(modifiers, "+")) } else { ui.pass() } }
        Button("One") { }.id("button")
        """)
        XCTAssertEqual(try press("tab", modifiers: 1), ["tab shift"])
        XCTAssertNil(screen.focused)
        XCTAssertEqual(try press("tab"), [])
        XCTAssertEqual(screen.focused?.style.id, "button")
    }

    func testAShortcutGoesToTheEmbeddedScreenUnderThePointerFirst() throws {
        let child = try openWithPass("on key(name) { if name == \"search\" { emit(\"child\", name) } else { ui.pass() } }\nRect().fillWidth().fillHeight()")
        let window = try open("on key(name) { emit(\"window\", name) }\nMedia(\"screen:child\").fillWidth().fillHeight()", embedding: ["screen:child": child])
        window.move(CGPoint(x: 100, y: 50), held: false)
        XCTAssertEqual(try press("f", modifiers: 18), ["child search"])
        XCTAssertEqual(try press("t", modifiers: 18), ["window cmdT"])
    }

    func testTheScreenThatHoldsTheKeyboardIsAskedBeforeTheOneUnderThePointer() throws {
        func child(_ name: String) throws -> Screen {
            try openWithPass("on key(name) { if name == \"tab\" || name == \"search\" { emit(\"\(name)\", name) } else { ui.pass() } }\nButton(\"One\") { }.id(\"button\")")
        }
        let first = try child("first"), second = try child("second")
        let window = try open("VStack(spacing: 0) { Media(\"screen:first\").frame(width: 200, height: 50); Media(\"screen:second\").frame(width: 200, height: 50) }", embedding: ["screen:first": first, "screen:second": second])
        first.key("tab", modifiers: 0)
        XCTAssertNotNil(first.focused)
        window.move(CGPoint(x: 100, y: 75), held: false)
        XCTAssertEqual(try press("tab"), ["first tab"])
        XCTAssertEqual(try press("f", modifiers: 18), ["first search"])
    }

    func testMarkedTextOrAnOpenMenuInAnEmbeddedScreenKeepsShortcuts() throws {
        let child = try open("TextField(\"Name\").id(\"name\").frame(width: 200, height: 100)")
        let window = try open("on key(name) { emit(\"window\", name) }\nMedia(\"screen:child\").fillWidth().fillHeight()", embedding: ["screen:child": child])
        var session: UInt32 = 0
        child.onFieldSync = { field, _ in session = UInt32(field?.editor.sessionID ?? 0) }
        XCTAssertTrue(child.focus(on: "name"))
        child.edit(1, session: session, range: nil, text: "に", selected: nil)
        XCTAssertEqual(try press("f", modifiers: 18), [])
        child.edit(2, session: session, range: nil, text: "", selected: nil)
        XCTAssertEqual(try press("f", modifiers: 18), ["window search"])
        window.move(CGPoint(x: 100, y: 50), held: false)
        window.click(CGPoint(x: 100, y: 50), button: 1)
        XCTAssertNotNil(child.openMenu)
        XCTAssertEqual(try press("f", modifiers: 18), [])
    }

    func testAPassedKeyStillScrolls() throws {
        let screen = try openWithPass("""
        on key(name) { if name == "end" { emit("end") } else { ui.pass() } }
        ScrollView { List(spacing: 0) { for row in range(100) key row { Rect().frame(width: 200, height: 50).onTap { emit("row", row) } } } }
        """)
        func first() -> [String] {
            events = []
            screen.frame(size, scale: 1, time: 1)
            screen.click(CGPoint(x: 100, y: 10))
            return events
        }
        XCTAssertEqual(try press("end"), ["end"])
        settle(screen)
        XCTAssertEqual(first(), ["row 0"])
        XCTAssertEqual(try press("pagedown"), [])
        settle(screen)
        XCTAssertEqual(first(), ["row 1"])
    }

    func testKeysScrollTheFirstShownListWhereverThePointerIs() throws {
        let list = "ScrollView { List(spacing: 0) { for row in range(100) key row { Rect().frame(width: 200, height: 10) } } }"
        let screen = try open("""
        state page = 1
        VStack(spacing: 0) {
            Rect().frame(width: 200, height: 20)
            Pager(selection: $page) { \(list).id("other"); ViewThatFits { \(list).frame(minWidth: 400).id("wide"); \(list).id("shown") }.frame(width: 200, height: 80) }.frame(width: 200, height: 80)
        }
        """)
        let shown = try XCTUnwrap(screen.element(withId: "shown")), other = try XCTUnwrap(screen.element(withId: "other"))
        screen.move(CGPoint(x: 100, y: 10), held: false)
        for (key, offset) in [("pagedown", 56), ("pagedown", 112), ("pageup", 56), ("space", 112), ("home", 0), ("end", 920)] as [(String, CGFloat)] {
            _ = try press(key)
            settle(screen)
            XCTAssertEqual(shown.scrollOffset.y, offset, key)
            XCTAssertEqual([other.scrollOffset.y, try XCTUnwrap(element(screen, "wide")).scrollOffset.y], [0, 0], key)
        }
    }

    func testAPageLeavesOutTheContentInsets() throws {
        let screen = try open(#"VStack { ScrollView { List(spacing: 0) { for row in range(100) key row { Rect().frame(width: 200, height: 10) } } }.contentInsets(top: 20, bottom: 10).id("list").frame(width: 200, height: 100) }"#)
        let list = try XCTUnwrap(screen.element(withId: "list")), start = list.scrollOffset.y
        _ = try press("pagedown")
        settle(screen)
        XCTAssertEqual(list.scrollOffset.y - start, 46)
    }

    private func longList() throws -> (Screen, Element) {
        let screen = try open(#"VStack { ScrollView { List(spacing: 0) { for row in range(100) key row { Rect().frame(width: 200, height: 50).onTap { emit("row", row) } } } }.id("list").frame(width: 200, height: 100) }"#)
        frame(screen, after: 1)
        return (screen, try XCTUnwrap(screen.element(withId: "list")))
    }

    func testPageKeysGlideAndASecondOneGoesOnFromTheGoal() throws {
        let (screen, list) = try longList(), page = list.pageDistance
        for (key, start, end) in [("pagedown", 0, page), ("space", page, page * 2), ("pageup", page * 2, page), ("end", page, list.maxScrollOffset), ("home", list.maxScrollOffset, 0)] {
            _ = try press(key)
            frame(screen, after: 1)
            XCTAssertNotEqual(list.scrollOffset.y, end, key)
            frame(screen, after: 0.08)
            XCTAssertGreaterThan(list.scrollOffset.y, min(start, end) - 1, key)
            XCTAssertLessThan(list.scrollOffset.y, max(start, end) + 1, key)
            XCTAssertNotEqual(list.scrollOffset.y, end, key)
            settle(screen)
            XCTAssertEqual(list.scrollOffset.y, end, accuracy: 0.01, key)
        }
        _ = try press("pagedown")
        frame(screen, after: 0.01)
        frame(screen, after: 0.08)
        _ = try press("pagedown")
        _ = try press("pagedown")
        settle(screen)
        XCTAssertEqual(list.scrollOffset.y, page * 3, accuracy: 0.01)
    }

    func testAHeldPageKeyAndReducedMotionJump() throws {
        let (screen, list) = try longList(), page = list.pageDistance
        _ = try press("pagedown", modifiers: 32)
        XCTAssertEqual(list.scrollOffset.y, page)
        _ = try press("down")
        XCTAssertEqual(list.scrollOffset.y, page + 40)
        hold(LoomStandardLibrary.reduceMotionOverride, true) { LoomStandardLibrary.reduceMotionOverride = $0 }
        _ = try press("pagedown")
        frame(screen, after: 1)
        XCTAssertEqual(list.scrollOffset.y, page * 2 + 40)
    }

    func testAPressStopsAGlidingList() throws {
        let (screen, list) = try longList()
        _ = try press("pagedown")
        frame(screen, after: 1)
        frame(screen, after: 0.05)
        let caught = list.scrollOffset.y
        XCTAssertLessThan(caught, list.pageDistance - 1)
        screen.click(CGPoint(x: 100, y: 50))
        settle(screen)
        XCTAssertEqual(list.scrollOffset.y, caught, accuracy: 0.01)
    }

    func testEscapeReachesTheDocumentThenTheHostAndLeavesTheAppWhenNothingTakesIt() throws {
        _ = try openWithPass("""
        state open = true
        on key(name) { if name == "escape" && open { open = false; emit("closed") } else { ui.pass() } }
        Rect().frame(width: 200, height: 100)
        """)
        Desktop.leave = { self.events.append("leave") }
        XCTAssertEqual(try press("escape"), ["closed"])
        XCTAssertEqual(try press("left") + press("escape"), ["leave"])
    }

    func testAFocusedFieldKeepsItsKeys() throws {
        let screen = try open("""
        on key(name) { emit("got", name) }
        VStack { TextField("Name").id("name") }
        """)
        XCTAssertTrue(screen.focus(on: "name"))
        XCTAssertEqual(try press("left") + press("escape"), [])
        XCTAssertEqual(try press("left"), ["got left"])
    }

    func testShiftAndAltEnterAddALineBeforeTheHostSubmits() throws {
        let screen = try open(#"VStack { TextField("Draft").id("draft").lineLimit(4).onTap { emit("send") } }"#)
        var keys: [String] = []
        screen.pressed = { [weak screen] id, name, _ in
            keys.append(name)
            screen?.submit(id)
            return true
        }
        XCTAssertTrue(screen.focus(on: "draft"))
        XCTAssertEqual(try press("enter", modifiers: 1), [])
        XCTAssertEqual(try press("enter", modifiers: 4), [])
        XCTAssertEqual(screen.text("draft"), "\n\n")
        XCTAssertEqual(keys, [])
        XCTAssertEqual(try press("enter"), ["send"])
        XCTAssertEqual(keys, ["enter"])
        XCTAssertEqual(screen.text("draft"), "\n\n")
    }

    func testEnterWithCommandNeverAddsALine() throws {
        for (action, expected) in [(".onTap { emit(\"send\") }", ["send"]), ("", [])] {
            let screen = try open("""
            VStack { TextField("Draft").id("draft").lineLimit(4)\(action) }
            """)
            XCTAssertTrue(screen.focus(on: "draft"))
            for modifiers in [17, 19, 22, 25] as [UInt32] {
                XCTAssertEqual(try press("enter", modifiers: modifiers), expected, "\(modifiers)")
                XCTAssertEqual(screen.text("draft"), "", "\(modifiers)")
            }
        }
    }

    func testTheDocumentIsToldThatEnterWithCommandSends() throws {
        let screen = try openWithPass("""
        on fieldKey(name, id, send) { emit("field", send); ui.pass() }
        VStack { TextField("Draft").id("draft").lineLimit(4).onTap { emit("sent") } }
        """)
        XCTAssertTrue(screen.focus(on: "draft"))
        for modifiers in [17, 19, 22, 25] as [UInt32] {
            XCTAssertEqual(try press("enter", modifiers: modifiers), ["field true", "sent"], "\(modifiers)")
        }
        XCTAssertEqual(try press("enter", modifiers: 4), ["field false"])
    }

    func testEnterNeverAddsALineToAPassword() throws {
        let screen = try open("""
        state password = ""
        VStack { TextField("Password", text: $password).id("password").secure(true).lineLimit(4).onChange { emit("changed", password) } }
        """)
        XCTAssertTrue(screen.focus(on: "password"))
        for modifiers in [0, 1, 4, 19] as [UInt32] {
            XCTAssertEqual(try press("enter", modifiers: modifiers), [], "\(modifiers)")
        }
        screen.type("a\nb")
        XCTAssertEqual(events, ["changed a b"])
        XCTAssertEqual(try press("enter"), [])
    }

    func testShiftEnterAddsALineToASecretFieldUnlessItIsAPassword() throws {
        for (secure, text) in [(false, "\n"), (true, "")] {
            let screen = try open("""
            VStack { TextField("Note").secretField("note").secure(\(secure)).lineLimit(4) }
            """)
            var submissions: [String] = []
            screen.submitted = { _, value in submissions.append(value) }
            XCTAssertTrue(screen.focus(on: "note"))
            XCTAssertEqual(try press("enter", modifiers: 1), [])
            XCTAssertEqual(screen.text("note"), text)
            XCTAssertEqual(submissions, secure ? [""] : [])
            XCTAssertEqual(try press("enter"), [])
            XCTAssertEqual(submissions, secure ? ["", ""] : [text])
        }
    }

    func testAnEmbeddedScreenGetsKeysBeforeTheOneAroundIt() throws {
        let child = try openWithPass("""
        on key(name) { if name == "left" { emit("child", name) } else { ui.pass() } }
        Rect().fillWidth().fillHeight()
        """)
        let window = try open("""
        on key(name) { emit("window", name) }
        VStack(spacing: 0) { Rect().frame(width: 200, height: 50); Media("screen:child").frame(width: 200, height: 50) }
        """, embedding: ["screen:child": child])
        window.move(CGPoint(x: 100, y: 75), held: false)
        XCTAssertEqual(try press("left"), ["child left"])
        XCTAssertEqual(try press("right"), ["window right"])
        window.move(CGPoint(x: 100, y: 25), held: false)
        XCTAssertEqual(try press("left"), ["window left"])
    }

    func testAClosedEmbeddedScreenGetsNoMoreKeys() throws {
        let child = try open("""
        on key(name) { emit("child", name) }
        Rect().fillWidth().fillHeight()
        """)
        let window = try open("""
        state open = true
        on key(name) { emit("window", name) }
        VStack(spacing: 0) { if open { Media("screen:child").frame(width: 200, height: 100) } }
        """, embedding: ["screen:child": child])
        window.move(CGPoint(x: 100, y: 50), held: false)
        XCTAssertEqual(try press("enter"), ["child return"])
        window.show(["open": .bool(false)])
        window.frame(size, scale: 1, time: 1)
        XCTAssertEqual(try press("enter"), ["window return"])
    }

    private let form = """
    state first = ""
    state last = ""
    VStack(spacing: 0) {
        TextField("First", text: $first).id("first").onTap { emit("sent", first) }
        VStack { TextField("Last", text: $last) }.id("last")
    }
    """

    func testKeysTypedIntoAFieldReachTheDocumentFirst() throws {
        let screen = try openWithPass("""
        on fieldKey(name, id, send, modifiers) { emit("field", name, id, send, join(modifiers, "+")) }
        on key(name) { emit("key", name) }
        \(form)
        """)
        XCTAssertEqual(try press("left"), ["key left"])
        #if LOOM_PLATFORM_SERVICES
        Platform.current.pasteboard.clearContents()
        _ = Platform.current.pasteboard.setString("new", forType: .string)
        Desktop.pasted(plain: false)
        XCTAssertEqual(events, ["key left", "key v"])
        #endif
        XCTAssertTrue(screen.focus(on: "first"))
        screen.type("ab")
        let names = ["left", "right", "up", "down", "home", "end", "tab", "escape"].map { ($0, $0) }
            + [("pageup", "pageUp"), ("pagedown", "pageDown"), ("backspace", "delete"), ("delete", "forwardDelete")]
        for (name, documented) in names { XCTAssertEqual(try press(name), ["field \(documented) first false "]) }
        XCTAssertEqual(try press("enter"), ["field return first true "])
        XCTAssertEqual(try press("enter", modifiers: 1), ["field return first false shift"])
        XCTAssertEqual(try press("left", modifiers: 18), ["field left first false ctrl"])
        XCTAssertEqual(try press("a", modifiers: 18), [])
        XCTAssertEqual(screen.runtime.value(of: "first")?.asString, "ab")
        #if LOOM_PLATFORM_SERVICES
        Desktop.pasted(plain: false)
        XCTAssertEqual(screen.runtime.value(of: "first")?.asString, "new")
        #endif
        XCTAssertTrue(screen.editing)
    }

    func testAPassedFieldKeyGoesOnToOnKeyAndThenToTheField() throws {
        let screen = try openWithPass("""
        on fieldKey(name, id) { emit("field", name); if name != "home" { ui.pass() } }
        on key(name) { emit("key", name); if name != "end" { ui.pass() } }
        \(form)
        """)
        XCTAssertTrue(screen.focus(on: "first"))
        screen.type("ab")
        XCTAssertEqual(try press("home"), ["field home"])
        XCTAssertEqual(try press("end"), ["field end", "key end"])
        XCTAssertEqual(try press("backspace"), ["field delete", "key delete"])
        XCTAssertEqual(screen.runtime.value(of: "first")?.asString, "a")
        XCTAssertEqual(try press("enter"), ["field return", "key return", "sent a"])
    }

    func testAPassedShiftReturnAddsALineOnlyToAMultilineField() throws {
        let screen = try openWithPass("""
        state note = ""
        state title = ""
        state moves = false
        on fieldKey(name, id, send, modifiers) { emit("field", name, id, send, join(modifiers, "+")); if moves { ui.focus("title") }; ui.pass() }
        VStack(spacing: 0) {
            TextField("Note", text: $note).lineLimit(3).id("note").onTap { emit("sent") }
            TextField("Title", text: $title).id("title")
        }
        """)
        XCTAssertTrue(screen.focus(on: "note"))
        screen.type("a")
        XCTAssertEqual(try press("enter", modifiers: 1), ["field return note false shift"])
        XCTAssertEqual(screen.runtime.value(of: "note")?.asString, "a\n")
        XCTAssertEqual(try press("enter"), ["field return note true ", "sent"])
        screen.change(0) { $0.set("moves", .bool(true)) }
        screen.frame(size, scale: 1, time: 1)
        XCTAssertEqual(try press("enter", modifiers: 1), ["field return note false shift"])
        XCTAssertEqual(screen.runtime.value(of: "note")?.asString, "a\n")
        XCTAssertEqual(screen.runtime.value(of: "title")?.asString, "")
    }

    func testAPassedKeyOrPasteStaysOutOfTheFieldThatTookTheFocus() throws {
        let actions: [(String, (Screen) throws -> Void)] = [
            ("backspace", { _ in _ = try self.press("backspace") }),
            ("delete", { _ in _ = try self.press("delete") }),
            ("enter", { _ in _ = try self.press("enter") }),
            ("paste", { $0.paste("pasted") }),
        ]
        for (name, act) in actions {
            let screen = try openWithPass("""
            state draft = "Important"
            state tag = ""
            on fieldKey(name) { ui.focus("draft", true); ui.pass() }
            on paste(id, text) { ui.focus("draft", true); ui.pass() }
            VStack(spacing: 0) {
                TextField("Draft", text: $draft).id("draft").onTap { emit("sent") }
                TextField("Tag", text: $tag).id("tag")
            }
            """)
            var field: Field?
            screen.onFieldSync = { current, _ in field = current }
            XCTAssertTrue(screen.focus(on: "tag"))
            events = []
            try act(screen)
            XCTAssertEqual(field?.element?.style.id, "draft", name)
            XCTAssertEqual(field?.edit.selected, "Important", name)
            XCTAssertEqual(screen.runtime.value(of: "draft")?.asString, "Important", name)
            XCTAssertEqual(screen.runtime.value(of: "tag")?.asString, "", name)
            XCTAssertEqual(events, [], name)
        }
    }

    func testMarkedTextKeepsItsKeys() throws {
        let screen = try openWithPass("on fieldKey(name) { emit(\"field\", name) }\n\(form)")
        var session: UInt32 = 0
        screen.onFieldSync = { field, _ in session = UInt32(field?.editor.sessionID ?? 0) }
        XCTAssertTrue(screen.focus(on: "first"))
        screen.edit(1, session: session, range: nil, text: "に", selected: nil)
        XCTAssertEqual(try press("backspace"), [])
        XCTAssertEqual(try press("backspace"), ["field delete"])
    }

    func testAFieldKeyCanMoveTheFocusAndSelect() throws {
        let screen = try openWithPass("""
        on fieldKey(name, id) { if name == "tab" { ui.focus(id == "first" ? "last" : "first", true) } else if name == "escape" { ui.unfocus() } else { ui.pass() } }
        \(form)
        """)
        var field: Field?
        screen.onFieldSync = { current, _ in field = current }
        XCTAssertTrue(screen.focus(on: "first"))
        screen.type("ab")
        screen.frame(size, scale: 1, time: 1)
        _ = try press("tab")
        XCTAssertEqual(field?.element?.parent?.style.id, "last")
        _ = try press("tab")
        XCTAssertEqual(field?.element?.style.id, "first")
        XCTAssertEqual(field?.edit.selected, "ab")
        _ = try press("escape")
        screen.frame(size, scale: 1, time: 2)
        XCTAssertFalse(screen.editing)
    }

    func testAFieldThatLosesTheFocusCanMoveOrEndIt() throws {
        let screen = try openWithPass("""
        on key(name) { if name == "end" { ui.focus("search") } else { ui.pass() } }
        VStack(spacing: 0) {
            SearchField("Search").id("search").onFocus { emit("search", focused); if !focused { ui.unfocus() } }
            TextField("A").id("a").onFocus { emit("a", focused); if !focused { ui.focus("b") } }
            TextField("B").id("b")
        }
        """)
        var field: Field?
        screen.onFieldSync = { current, _ in field = current }
        XCTAssertTrue(screen.focus(on: "search"))
        XCTAssertEqual(try press("escape"), ["search false"])
        XCTAssertFalse(screen.editing)
        XCTAssertTrue(screen.focus(on: "a"))
        XCTAssertEqual(try press("escape"), ["a false"])
        screen.frame(size, scale: 1, time: 1)
        XCTAssertTrue(screen.editing)
        XCTAssertEqual(field?.element?.style.id, "b")
    }

    func testAPassedKeyOrPasteSeesWhatTheHandlerChanged() throws {
        let screen = try openWithPass("""
        state code = ""
        on fieldKey(name) { if name == "delete" { code = "" }; ui.pass() }
        on paste(id, text) { code = ""; ui.pass() }
        TextField("Code", text: $code).id("code")
        """)
        var session: UInt32 = 0
        screen.onFieldSync = { field, _ in session = UInt32(field?.editor.sessionID ?? 0) }
        func code() -> String? { screen.runtime.value(of: "code")?.asString }
        XCTAssertTrue(screen.focus(on: "code"))
        screen.type("1234")
        _ = try press("left")
        XCTAssertEqual(code(), "1234")
        _ = try press("backspace")
        XCTAssertEqual(code(), "")
        screen.type("old")
        screen.paste("new")
        XCTAssertEqual(code(), "new")
        screen.edit(4, session: session, range: nil, text: "newer", selected: nil)
        XCTAssertEqual(code(), "newer")
    }

    func testAPassedKeyEndsWhenItsFieldIsGone() throws {
        let screen = try openWithPass("""
        state open = true
        on fieldKey(name) { open = false; ui.pass() }
        VStack { if open { TextField("Name").id("name").onTap { emit("sent") } } }
        """)
        XCTAssertTrue(screen.focus(on: "name"))
        XCTAssertEqual(try press("enter"), [])
        screen.frame(size, scale: 1, time: 1)
        XCTAssertFalse(screen.editing)
    }

    func testAPassedReturnStillSendsAfterEndingTheFocus() throws {
        let screen = try openWithPass("""
        on fieldKey(name) { if name == "return" { ui.unfocus() }; ui.pass() }
        \(form)
        """)
        XCTAssertTrue(screen.focus(on: "first"))
        screen.type("ab")
        XCTAssertEqual(try press("enter"), ["sent ab"])
        screen.frame(size, scale: 1, time: 1)
        XCTAssertFalse(screen.editing)
    }

    func testFocusFindsWhatTheSameActionShows() throws {
        let screen = try openWithPass("""
        state step = 1
        state first = "old"
        on next() { step = 2; ui.focus("name") }
        on fill() { first = "abcdef"; ui.focus("first", true) }
        VStack(spacing: 0) {
            if step == 1 { VStack { TextField("One") }.id("name") } else { HStack { TextField("Two").id("two") }.id("name") }
            TextField("First", text: $first).id("first")
        }
        """)
        var field: Field?
        screen.onFieldSync = { current, _ in field = current }
        screen.send("next")
        screen.frame(size, scale: 1, time: 1)
        XCTAssertEqual(field?.element?.style.id, "two")
        XCTAssertTrue(screen.editing)
        XCTAssertTrue(screen.focus(on: "first"))
        screen.send("fill")
        screen.frame(size, scale: 1, time: 2)
        XCTAssertEqual(field?.edit.selected, "abcdef")
    }

    func testAFocusThatWaitedTakesItFromAnEmbeddedField() throws {
        let child = try open("TextField(\"Inner\").id(\"inner\")")
        let window = try openWithPass("""
        state open = false
        on show() { open = true; ui.focus("search") }
        VStack(spacing: 0) { Media("screen:child").frame(width: 200, height: 50); if open { TextField("Search").id("search") } }
        """, embedding: ["screen:child": child])
        XCTAssertTrue(child.focus(on: "inner"))
        window.send("show")
        window.frame(size, scale: 1, time: 1)
        XCTAssertFalse(child.editing)
        XCTAssertTrue(window.editing)
    }

    func testFocusCanGoToATimePicker() throws {
        let screen = try openWithPass("""
        on fieldKey(name) { if name == "tab" { ui.focus("time") } else { ui.pass() } }
        VStack(spacing: 0) {
            TextField("Name").id("name")
            TimePicker(time: ["hours": 9, "minutes": 5]).frame(width: 120, height: 30).id("time").onChange { emit("time", newValue.hours) }
        }
        """)
        XCTAssertTrue(screen.focus(on: "name"))
        XCTAssertEqual(try press("tab"), [])
        screen.type("2")
        XCTAssertEqual(events, ["time 2"])
        XCTAssertEqual(try press("left"), [])
        XCTAssertTrue(screen.editing)
    }

    func testOnlyTextAndSearchFieldsAskTheDocument() throws {
        let screen = try openWithPass("""
        state code = ""
        state amount = ""
        on fieldKey(name) { emit("field", name) }
        on paste(id, text) { emit("paste", text) }
        VStack(spacing: 0) { CodeField(count: 4, code: $code).id("code"); KeyEntry(text: amount).frame(width: 200, height: 40).id("entry").onChange { emit("entry", newValue.text) } }
        """)
        XCTAssertTrue(screen.focus(on: "code"))
        XCTAssertEqual(try press("left"), [])
        screen.paste("1234")
        XCTAssertEqual(events, [])
        XCTAssertEqual(screen.runtime.value(of: "code")?.asString, "1234")
        XCTAssertTrue(screen.focus(on: "entry"))
        events = []
        screen.paste("7")
        XCTAssertEqual(events, ["entry 7"])
    }

    func testAChangeThatMovesTheFocusReportsTheNewField() throws {
        let screen = try openWithPass("VStack(spacing: 0) { TextField(\"A\").id(\"a\").onChange { ui.focus(\"b\") }; TextField(\"B\").id(\"b\") }")
        var reported: [String] = []
        screen.onFieldSync = { field, _ in reported.append(field?.element?.style.id ?? "none") }
        XCTAssertTrue(screen.focus(on: "a"))
        screen.type("x")
        XCTAssertEqual(reported.last, "b")
    }

    func testFocusWaitsForAFieldThatIsAboutToAppear() throws {
        let screen = try openWithPass("""
        state open = false
        on key(name) { if name == "end" { open = true; ui.focus("search") } else if name == "home" { ui.focus("missing") } else { ui.pass() } }
        VStack { Text("Title"); if open { TextField("Search").id("search") } }
        """)
        _ = try press("home")
        screen.frame(size, scale: 1, time: 1)
        XCTAssertFalse(screen.editing)
        _ = try press("end")
        XCTAssertFalse(screen.editing)
        screen.frame(size, scale: 1, time: 2)
        XCTAssertTrue(screen.editing)
        screen.unfocus()
        screen.frame(size, scale: 1, time: 3)
        XCTAssertFalse(screen.editing)
    }

    func testAPasteReachesTheDocumentFirst() throws {
        let screen = try openWithPass("""
        on paste(id, text) { emit("paste", id, text); if text != "take" { ui.pass() } }
        state first = ""
        VStack { TextField("First", text: $first).id("first"); TextField("Code").secretField("code").id("code") }
        """)
        var session: UInt32 = 0
        screen.onFieldSync = { field, _ in session = UInt32(field?.editor.sessionID ?? 0) }
        XCTAssertTrue(screen.focus(on: "first"))
        events = []
        screen.edit(4, session: session, range: nil, text: "take", selected: nil)
        screen.edit(4, session: session, range: nil, text: "a", selected: nil)
        screen.edit(0, session: session, range: nil, text: "b", selected: nil)
        screen.paste("take")
        screen.paste("c")
        XCTAssertEqual(events, ["paste first take", "paste first a", "paste first take", "paste first c"])
        XCTAssertEqual(screen.runtime.value(of: "first")?.asString, "abc")
        XCTAssertTrue(screen.focus(on: "code"))
        events = []
        screen.edit(4, session: session, range: nil, text: "take", selected: nil)
        XCTAssertEqual(events, ["paste code "])
        XCTAssertEqual(screen.text("code"), "take")
    }

    func testAnEmbeddedFieldKeepsNavigationAndReturnWithoutAWindowHandler() throws {
        let child = try open("""
        on key(name) { emit("child", name) }
        TextField("Name").id("name").onTap { emit("sent") }.frame(width: 200, height: 100)
        """)
        _ = try open("on key(name) { emit(\"page\", name) }\nMedia(\"screen:child\").fillWidth().fillHeight()", embedding: ["screen:child": child])
        XCTAssertTrue(child.focus(on: "name"))
        child.type("ab")
        XCTAssertEqual(try press("left") + press("backspace") + press("enter"), ["sent"])
        XCTAssertEqual(child.text("name"), "b")
    }

    func testAnEmbeddedFieldAsksItsOwnDocument() throws {
        let child = try openWithPass("on fieldKey(name, id) { emit(\"child\", name, id) }\non paste(id, text) { emit(\"child paste\", text) }\nTextField(\"Name\").id(\"name\")")
        let window = try openWithPass("""
        on fieldKey(name) { emit("window", name) }
        on paste(id, text) { emit("window paste", text) }
        Media("screen:child").fillWidth().fillHeight()
        """, embedding: ["screen:child": child])
        XCTAssertTrue(child.focus(on: "name"))
        XCTAssertEqual(try press("tab"), ["child tab name"])
        events = []
        window.paste("x")
        XCTAssertEqual(events, ["child paste x"])
    }
}
