@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class FieldTests: ScreenTestCase {
    private final class Measurer: TextMeasurer {
        func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize { CGSize(width: 40, height: 16) }
        func imageSize(_ element: Element) -> CGSize { .zero }
    }

    private func open(_ source: String) throws -> (LoomLayoutSession, Field) {
        let session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: Measurer())
        var found: Element?
        session.layout(in: CGSize(width: 300, height: 100)).forEachDescendant { if Field.takes($0) { found = $0 } }
        return (session, Field(try XCTUnwrap(found), session: 1, since: 0))
    }

    private func type(_ text: String, into field: Field, _ session: LoomLayoutSession) {
        _ = field.editor.commitText(text, newCursorPosition: 1, session: 1)
        if let saved = field.unsaved(), let element = field.element { session.runtime.writeBinding(element, .string(saved)) }
        _ = session.layout(in: CGSize(width: 300, height: 100))
        _ = field.sync()
    }

    func testUnboundFieldKeepsTypedText() throws {
        let (session, field) = try open("""
        VStack { TextField("Name") }
        """)
        type("ab", into: field, session)
        XCTAssertEqual(field.edit.text, "ab")
    }

    private func nameScreen() throws -> Screen {
        let size = CGSize(width: 300, height: 100)
        let screen = try open(#"VStack { TextField("Name").id("name") }"#, size: size)
        return screen
    }

    func testLinesPastedIntoAOneLineFieldKeepASpaceBetweenThem() throws {
        prepareDesktopText()
        for (limit, expected) in [("", "one two three"), (".lineLimit(4)", "one\ntwo\n\nthree\n")] {
            let document = try LoomCompiler.compile("VStack { TextField(\"Name\").id(\"name\")\(limit) }"), size = CGSize(width: 300, height: 200)
            let screen = try Screen(document: document, title: "", size: size, state: [:])
            screen.frame(size, scale: 1, time: 0)
            XCTAssertTrue(screen.focus(on: "name"))
            screen.frame(size, scale: 1, time: 0)
            screen.paste("one\r\ntwo\n\nthree\n")
            XCTAssertEqual(screen.painter.field?.edit.text, expected)
            let field = try XCTUnwrap(screen.painter.field)
            field.edit.select(0..<field.edit.text.utf16.count)
            screen.edit(4, session: field.session, range: nil, text: "one\r\ntwo\n\nthree\n", selected: nil)
            XCTAssertEqual(field.edit.text, expected)
        }
    }

    func testPastingOnlyLineBreaksLeavesAOneLineFieldAsItIs() throws {
        for (kind, options) in [("TextField", ""), ("TextField", ".allow(\"[a-z ]\")"), ("SearchField", "")] {
            let (screen, field) = try noteScreen("hello world", options, kind: kind), name = kind + options
            screen.type("s")
            screen.key("z", modifiers: 16)
            field.edit.select(6..<11)
            for text in ["\n", "\r\n", "\n\n", "\u{2028}"] {
                screen.paste(text)
                screen.edit(4, session: field.session, range: nil, text: text, selected: nil)
                XCTAssertEqual(field.edit.text, "hello world", name)
                XCTAssertEqual(field.edit.selected, "world", name)
                XCTAssertTrue(field.edit.canRedo, name)
            }
            screen.edit(1, session: field.session, range: nil, text: "ni", selected: nil)
            screen.paste("\r\n")
            screen.edit(4, session: field.session, range: nil, text: "\r\n", selected: nil)
            XCTAssertEqual(field.edit.text, "hello ni", name)
            XCTAssertEqual(field.edit.marked, 6..<8, name)
        }
    }

    func testExternalReplacementBringsTheCaretBackIntoView() throws {
        prepareDesktopText()
        let size = CGSize(width: 200, height: 100)
        let screen = try open(#"""
        state text = ""
        VStack { TextField("Message", text: $text).id("message").frame(width: 120, height: 32) }
        """#, size: size)
        var synced: Field?
        screen.onFieldSync = { field, _ in synced = field }
        XCTAssertTrue(screen.focus(on: "message"))
        screen.type(String(repeating: "a long message ", count: 12))
        let field = try XCTUnwrap(synced)
        XCTAssertGreaterThan(field.shift, 0)
        screen.change(0) { $0.set("text", .string("")) }
        screen.frame(size, scale: 1, time: 1)
        XCTAssertEqual(field.edit.text, "")
        XCTAssertEqual(field.shift, 0)
    }

    func testHostReplacementUsesTheNewUTF16Caret() throws {
        let screen = try nameScreen()
        XCTAssertTrue(screen.focus(on: "name"))
        screen.setText("name", "\u{e9}X", caret: 1)
        screen.setText("name", "e\u{301}X", caret: 2)
        screen.type("!")
        XCTAssertEqual(Array(screen.text("name").utf16), Array("e\u{301}!X".utf16))
    }

    func testEquivalentReplacementReachesTheHostOnce() throws {
        let screen = try nameScreen()
        screen.setText("name", "e\u{301}")
        var changes: [[UInt16]] = []
        screen.typed = { _, text, _ in changes.append(Array(text.utf16)) }
        for _ in 0..<2 {
            XCTAssertTrue(screen.focus(on: "name", selectAll: true))
            screen.type("\u{e9}")
        }
        XCTAssertEqual(Array(screen.text("name").utf16), [0xe9])
        XCTAssertEqual(changes, [[0xe9]])
    }

    func testFieldEmptiedByItsDocumentShowsItsStart() throws {
        prepareDesktopText()
        let size = CGSize(width: 300, height: 100)
        let screen = try make("""
        state text = ""
        on clear() { text = "" }
        VStack { TextField("Message", text: $text).frame(width: 120, height: 32).id("name") }
        """, size: size)
        var focused: Field?
        screen.onFieldSync = { field, _ in focused = field }
        screen.frame(size, scale: 1, time: 0)
        XCTAssertTrue(screen.focus(on: "name"))
        screen.type(String(repeating: "long message ", count: 12))
        screen.frame(size, scale: 1, time: 0.1)
        let field = try XCTUnwrap(focused)
        XCTAssertGreaterThan(field.shift, 0)
        XCTAssertTrue(screen.send("clear"))
        screen.frame(size, scale: 1, time: 0.2)
        XCTAssertEqual(field.edit.text, "")
        XCTAssertEqual(field.shift, 0)
    }

    func testHostReplacementInvalidatesTheColumnAtTheSameOffset() throws {
        let screen = try nameScreen()
        var focused: Field?
        screen.onFieldSync = { field, _ in focused = field }
        XCTAssertTrue(screen.focus(on: "name"))
        let field = try XCTUnwrap(focused)
        screen.setText("name", "\u{e9}ab", caret: 3)
        field.place(FieldSpot(offset: 3, line: 0, column: 24))
        XCTAssertNotNil(field.spot)
        screen.setText("name", "e\u{301}ab", caret: 3)
        XCTAssertEqual(field.edit.caret, 3)
        XCTAssertNil(field.spot)
    }

    func testTheKeyboardActionHandsASecretFieldToTheHost() throws {
        let size = CGSize(width: 300, height: 100)
        let screen = try open(#"VStack { TextField("Password").secretField("password") }"#, size: size)
        var focused: Field?
        var submitted: [String] = []
        screen.onFieldSync = { field, _ in focused = field }
        screen.submitted = { submitted.append("\($0) \($1)") }
        XCTAssertTrue(screen.focus(on: "password"))
        screen.type("hunter")
        let session = try XCTUnwrap(focused).session
        XCTAssertTrue(screen.imePerformAction(4, session: UInt64(session)))
        XCTAssertEqual(submitted, ["password hunter"])
    }

    func testFieldRejectsTextItsAllowPatternDoesNotMatch() throws {
        let (session, field) = try open("""
        state amount = ""
        VStack { TextField("Amount", text: $amount).allow("[0-9.,]") }
        """)
        type("12", into: field, session)
        field.edit.select(0..<2)
        type("abc", into: field, session)
        field.edit.replace(with: "abc")
        field.edit.mark(with: "abc")
        field.edit.unmark()
        XCTAssertEqual(field.edit.text, "12")
        XCTAssertEqual(field.edit.selection, 0..<2)
    }

    func testAnUnfinishedDraftReachesTheBindingOnlyWithoutAnAllowPattern() throws {
        let cases = [("", ["12x", "12xy"]), (".allow(\"[0-9]\")", []), (".allow(\"[a-z]\")", ["12xy"])]
        for (modifier, expected) in cases {
            let size = CGSize(width: 300, height: 100)
            let screen = try Screen(document: LoomCompiler.compile("""
            state amount = "12"
            VStack { TextField("Amount", text: $amount).id("amount")\(modifier).onChange { emit("changed", amount) } }
            """), title: "", size: size, state: [:])
            var session: UInt64?, changes: [String] = []
            screen.onFieldSync = { field, _ in session = field?.editor.sessionID }
            screen.hear { _, args in changes.append(args.map(\.text).joined()) }
            screen.frame(size, scale: 1, time: 0)
            XCTAssertTrue(screen.focus(on: "amount"))
            let id = UInt32(try XCTUnwrap(session))
            for draft in ["x", "xy"] { screen.edit(1, session: id, range: nil, text: draft, selected: nil) }
            XCTAssertEqual(changes, modifier.isEmpty ? ["12x", "12xy"] : [], modifier)
            screen.edit(2, session: id, range: nil, text: "", selected: nil)
            XCTAssertEqual(changes, expected, modifier)
        }
    }

    func testADraftOverTheLimitReachesTheBindingOnlyWhenItIsFinished() throws {
        let size = CGSize(width: 300, height: 100)
        let screen = try Screen(document: LoomCompiler.compile("""
        state code = "12"
        VStack { TextField("Code", text: $code).id("code").limit(3).onChange { emit("changed", code) } }
        """), title: "", size: size, state: [:])
        var session: UInt64?, changes: [String] = []
        screen.onFieldSync = { field, _ in session = field?.editor.sessionID }
        screen.hear { _, args in changes.append(args.map(\.text).joined()) }
        screen.frame(size, scale: 1, time: 0)
        XCTAssertTrue(screen.focus(on: "code"))
        let id = UInt32(try XCTUnwrap(session))
        for (draft, expected) in [("a", ["12a"]), ("abc", ["12a"]), ("b", ["12a", "12b"]), ("cde", ["12a", "12b"])] {
            screen.edit(1, session: id, range: nil, text: draft, selected: nil)
            XCTAssertEqual(changes, expected, draft)
        }
        screen.edit(2, session: id, range: nil, text: "", selected: nil)
        XCTAssertEqual(changes, ["12a", "12b", "12c"])
    }

    func testBoundFieldShowsAValueRestoredByItsAction() throws {
        let (session, field) = try open("""
        state code = ""
        VStack { TextField("Code", text: $code).onChange { if code == "1234" { code = "123" } } }
        """)
        type("123", into: field, session)
        type("4", into: field, session)
        XCTAssertEqual(field.edit.text, "123")
    }

    func testACompositionOutlivesFramesInAFieldThatFormatsItsText() throws {
        let size = CGSize(width: 300, height: 100)
        let screen = try make("""
        state name = ""
        VStack { TextField("Name", text: $name).id("name").onChange { name = replace(newValue, " ", "") } }
        """, size: size)
        var focused: Field?
        screen.onFieldSync = { field, _ in focused = field }
        screen.frame(size, scale: 1, time: 0)
        XCTAssertTrue(screen.focus(on: "name"))
        let field = try XCTUnwrap(focused)
        for (frame, draft) in ["ni", "ni h", "ni hao"].enumerated() {
            screen.edit(1, session: field.session, range: nil, text: draft, selected: nil)
            screen.frame(size, scale: 1, time: Double(frame))
            XCTAssertEqual(field.edit.text, draft)
            XCTAssertEqual(field.edit.marked, 0..<draft.count)
        }
        screen.edit(0, session: field.session, range: nil, text: "你 好", selected: nil)
        XCTAssertEqual(field.edit.text, "你好")
        XCTAssertNil(field.edit.marked)
    }

    func testSelectingEverythingFinishesAComposition() throws {
        let (screen, field) = try noteScreen("")
        let actions: [(String, () -> Void)] = [("tab", { screen.key("tab", modifiers: 0) }), ("shift-tab", { screen.key("tab", modifiers: 1) }), ("focus", { XCTAssertTrue(screen.focus(on: "note", selectAll: true)) })]
        for (action, select) in actions {
            field.edit.select(0..<field.edit.length)
            screen.type("hello")
            screen.edit(1, session: field.session, range: nil, text: "ni", selected: nil)
            XCTAssertEqual(field.edit.marked, 5..<7, action)
            select()
            XCTAssertNil(field.edit.marked, action)
            XCTAssertEqual(field.edit.selected, "helloni", action)
            XCTAssertEqual(screen.runtime.value(of: "note")?.asString, "helloni", action)
            screen.edit(0, session: field.session, range: nil, text: "x", selected: nil)
            XCTAssertEqual(field.edit.text, "x", action)
        }
        screen.edit(1, session: field.session, range: nil, text: "ni", selected: nil)
        screen.perform(try XCTUnwrap(screen.accessNodes().first { $0.element === field.element }), .edit, value: .nan, text: "new")
        XCTAssertEqual(field.edit.text, "new")
        XCTAssertNil(field.edit.marked)
    }

    func testAccessibilityReplacesTheWholeTextWhenTheFilterRefusesTheComposition() throws {
        for text in ["99", ""] {
            let (screen, field) = try noteScreen("12", ".allow(\"[0-9]\")")
            screen.edit(1, session: field.session, range: nil, text: "ni", selected: nil)
            XCTAssertEqual(field.edit.marked, 2..<4)
            screen.perform(try XCTUnwrap(screen.accessNodes().first { $0.element === field.element }), .edit, value: .nan, text: text)
            XCTAssertEqual(field.edit.text, text)
            XCTAssertNil(field.edit.marked)
            XCTAssertEqual(screen.runtime.value(of: "note")?.asString, text)
        }
    }

    func testFocusSkipsFieldsInsideHiddenContainers() throws {
        let size = CGSize(width: 300, height: 200)
        let screen = try open("""
        state hidden = true
        VStack {
            TextField("First").id("first")
            VStack { TextField("Middle").id("middle") }.hidden(hidden)
            TextField("Last").id("last")
        }
        """, size: size)
        XCTAssertFalse(screen.focus(on: "middle"))
        XCTAssertTrue(screen.focus(on: "first"))
        screen.key("tab", modifiers: 0)
        XCTAssertEqual(screen.accessNodes().first(where: \.focused)?.label, "Last")
        XCTAssertTrue(screen.focus(on: "last"))
        screen.key("tab", modifiers: 1)
        XCTAssertEqual(screen.accessNodes().first(where: \.focused)?.label, "First")

        screen.change(0) { $0.set("hidden", .bool(false)) }
        screen.frame(size, scale: 1, time: 1)
        XCTAssertTrue(screen.focus(on: "middle"))
        screen.change(0) { $0.set("hidden", .bool(true)) }
        screen.frame(size, scale: 1, time: 2)
        XCTAssertFalse(screen.editing)
    }

    func testTabSkipsOptedOutFieldsWithoutBlockingExplicitFocus() throws {
        let size = CGSize(width: 300, height: 200)
        let screen = try open("""
        state include = false
        VStack {
            TextField("First").id("first")
            TextField("Middle").id("middle").focusable(false)
            VStack { TextField("Last").id("last") }.focusable(include)
        }
        """, size: size)
        XCTAssertFalse(screen.hasMultipleFields)
        XCTAssertTrue(screen.focus(on: "last"))
        screen.key("tab", modifiers: 1)
        XCTAssertEqual(screen.accessNodes().first(where: \.focused)?.label, "First")
        screen.key("tab", modifiers: 0)
        XCTAssertEqual(screen.accessNodes().first(where: \.focused)?.label, "First")

        screen.change(0) { $0.set("include", .bool(true)) }
        screen.frame(size, scale: 1, time: 1)
        XCTAssertTrue(screen.hasMultipleFields)
        screen.key("tab", modifiers: 0)
        XCTAssertEqual(screen.accessNodes().first(where: \.focused)?.label, "Last")
        screen.key("tab", modifiers: 1)
        XCTAssertEqual(screen.accessNodes().first(where: \.focused)?.label, "First")
        XCTAssertTrue(screen.focus(on: "middle"))
        screen.frame(size, scale: 1, time: 2)
        XCTAssertEqual(screen.accessNodes().first(where: \.focused)?.label, "Middle")
    }

    func testFocusOnlyVisitsTheSelectedPagerPage() throws {
        let size = CGSize(width: 300, height: 200)
        let screen = try make("""
        state page = 0
        on check() { emit("current", focusedField) }
        Pager(selection: $page) {
            VStack { TextField("First").id("first") }
            VStack { TextField("Second").id("second") }
        }
        """, size: size)
        var current: String?
        screen.hear { _, args in current = args.first?.text }
        screen.frame(size, scale: 1, time: 0)
        XCTAssertFalse(screen.hasMultipleFields)
        XCTAssertFalse(screen.focus(on: "second"))
        XCTAssertTrue(screen.focus(on: "first"))
        screen.key("tab", modifiers: 0)
        screen.send("check")
        XCTAssertEqual(current, "first")
        screen.key("tab", modifiers: 1)
        screen.send("check")
        XCTAssertEqual(current, "first")

        screen.change(0) { $0.set("page", .int(1)) }
        screen.frame(size, scale: 1, time: 1)
        XCTAssertFalse(screen.editing)
        screen.send("check")
        XCTAssertEqual(current, "")
        XCTAssertFalse(screen.focus(on: "first"))
        XCTAssertTrue(screen.focus(on: "second"))
        screen.key("tab", modifiers: 1)
        screen.send("check")
        XCTAssertEqual(current, "second")
    }

    func testFocusLeavesAnInactiveAlternative() throws {
        let size = CGSize(width: 300, height: 100)
        let screen = try open("""
        ViewThatFits {
            VStack { TextField("Wide").id("wide") }.frame(minWidth: 500)
            TextField("Narrow").id("narrow")
        }
        """, size: size)
        XCTAssertFalse(screen.focus(on: "wide"))
        XCTAssertTrue(screen.focus(on: "narrow"))
        screen.frame(CGSize(width: 600, height: 100), scale: 1, time: 1)
        XCTAssertFalse(screen.editing)
        XCTAssertTrue(screen.focus(on: "wide"))
    }

    func testAPressOnTheTitleBarKeepsTheFieldFocused() throws {
        let size = CGSize(width: 200, height: 100), titleBar = CGPoint(x: 100, y: -10)
        let screen = try open("""
        VStack { TextField("Name").id("name") }
        """, size: size)
        XCTAssertTrue(screen.focus(on: "name"))
        screen.click(titleBar)
        XCTAssertTrue(screen.editing)
        screen.down(CGPoint(x: 100, y: 90), button: 0, clicks: 1, modifiers: 0)
        XCTAssertFalse(screen.editing)
    }

    func testAPressBesideAFieldFocusesIt() throws {
        let size = CGSize(width: 200, height: 120)
        let screen = try open("""
        VStack(spacing: 0) {
            HStack(spacing: 0) { Rect().frame(width: 50, height: 40); TextField("Name").id("name").frame(width: 150, height: 40) }
            HStack(spacing: 0) { Rect().frame(width: 50, height: 40); TextField("Off").id("off").disabled(true).frame(width: 150, height: 40) }
            Rect().frame(width: 200, height: 40).onTap { emit("tap") }
        }
        """, size: size)
        func click(_ y: CGFloat) {
            screen.click(CGPoint(x: 20, y: y))
        }
        click(20)
        XCTAssertEqual(screen.painter.field?.element?.style.id, "name")
        let field = screen.painter.field
        click(20)
        XCTAssertTrue(screen.painter.field === field)
        click(60)
        XCTAssertNil(screen.painter.field)
        click(20)
        click(100)
        XCTAssertNil(screen.painter.field)
    }

    func testAPressAroundAnEmbeddedScreenEndsItsEditing() throws {
        let size = CGSize(width: 200, height: 100)
        let window = try Screen(document: LoomCompiler.compile("Media(\"screen:child\").padding(20).frame(width: 200, height: 100)"), title: "", size: size, state: [:])
        let child = try Screen(document: LoomCompiler.compile("VStack { TextField(\"Name\").id(\"name\") }"), title: "", size: size, state: [:])
        window.embedded = { $0 == "screen:child" ? child : nil }
        window.frame(size, scale: 1, time: 0)
        XCTAssertTrue(child.focus(on: "name"))
        window.down(CGPoint(x: 5, y: 5), button: 0, clicks: 1, modifiers: 0)
        XCTAssertFalse(child.editing)
    }

    func testFocusedFieldTracksTheNearestIdAndClearsOnBlur() throws {
        let document = try LoomCompiler.compile("""
        state query = ""
        state locked = false
        state shown = true
        on check() { emit("current", focusedField) }
        VStack {
            SearchField("Search", text: $query).id("search").disabled(locked)
                .onFocus { emit("focus", focused, focusedField) }
            if shown { VStack { TextField("Name") }.id("group") }
            TextField("Password").secretField("password")
            Text("[" + focusedField + "]")
        }
        """)
        let size = CGSize(width: 300, height: 200)
        let screen = try Screen(document: document, title: "", size: size, state: [:])
        var events: [[String]] = []
        screen.hear { _, args in events.append(args.map(\.text)) }
        screen.frame(size, scale: 1, time: 0)
        XCTAssertTrue(screen.focus(on: "search"))
        XCTAssertTrue(screen.focus(on: "search"))
        screen.frame(size, scale: 1, time: 0.1)
        XCTAssertEqual(screen.accessNodes().last?.label, "[search]")
        screen.key("tab", modifiers: 0)
        screen.send("check")
        screen.key("tab", modifiers: 0)
        XCTAssertTrue(screen.editing)
        screen.send("check")
        screen.key("tab", modifiers: 1)
        screen.send("check")
        screen.key("escape", modifiers: 0)
        screen.send("check")
        XCTAssertEqual(events, [["true", "search"], ["false", ""], ["group"], [""], ["group"], [""]])
        events.removeAll()
        XCTAssertTrue(screen.focus(on: "search"))
        screen.change(0) { $0.set("locked", .bool(true)) }
        screen.frame(size, scale: 1, time: 1)
        screen.key("tab", modifiers: 0)
        screen.send("check")
        screen.change(0) { $0.set("shown", .bool(false)) }
        screen.frame(size, scale: 1, time: 2)
        screen.frame(size, scale: 1, time: 3)
        XCTAssertEqual(screen.accessNodes().last?.label, "[]")
        screen.send("check")
        XCTAssertEqual(events, [["true", "search"], ["false", ""], ["group"], [""]])
    }

    func testPlainReturnAddsNoLineToATallFieldAndShiftReturnAddsOne() throws {
        let (screen, field) = try noteScreen("one", ".lineLimit(4)")
        screen.key("enter", modifiers: 0)
        XCTAssertEqual(field.edit.text, "one")
        screen.key("enter", modifiers: 1)
        XCTAssertEqual(field.edit.text.filter(\.isNewline).count, 1)
    }

    func testReturnOfAKeyboardOnTheScreenAddsALineOnlyWhereNothingIsSubmitted() throws {
        for (options, text, submits) in [(".lineLimit(4)", "one\n", 0), (".lineLimit(4).onTap { emit(\"sent\", note) }", "one", 1), ("", "one", 0), (".lineLimit(4).secure()", "one", 0)] {
            let (screen, field) = try noteScreen("one", options)
            var sent = 0
            screen.hear { name, _ in if name == "sent" { sent += 1 } }
            field.edit.place(3)
            XCTAssertTrue(screen.imePerformAction(100, session: field.editor.sessionID), options)
            XCTAssertEqual(field.edit.text, text, options)
            XCTAssertEqual(sent, submits, options)
        }
    }

    private func noteScreen(_ note: String, _ options: String = "", kind: String = "TextField") throws -> (Screen, Field) {
        prepareDesktopText()
        let size = CGSize(width: 300, height: 400)
        let screen = try make("""
        state note = "\(note)"
        VStack { \(kind)("Note", text: $note)\(options).id("note").fillWidth() }
        """, size: size)
        var focused: Field?
        screen.onFieldSync = { field, _ in focused = field }
        screen.frame(size, scale: 1, time: 0)
        XCTAssertTrue(screen.focus(on: "note"))
        return (screen, try XCTUnwrap(focused))
    }

    private func point(_ screen: Screen, _ field: Field, on letter: Int, _ part: CGFloat = 0.5) throws -> CGPoint {
        let left = try XCTUnwrap(screen.caret(field.session, letter..<letter)), right = try XCTUnwrap(screen.caret(field.session, letter + 1..<letter + 1))
        return CGPoint(x: left.minX + (right.minX - left.minX) * part, y: left.midY)
    }

    func testAGrowingFieldIsAsTallAsTheLinesItDraws() throws {
        prepareDesktopText()
        let size = CGSize(width: 300, height: 200)
        for padding in ["", ".padding(leading: 30)", ".padding(h: 16)"] {
            for width in stride(from: 120, through: 200, by: 2) {
                let screen = try open("""
                state note = "hello wonderful world of things"
                VStack { TextField("Note", text: $note).lineLimit(4)\(padding).id("note").frame(width: \(width)) }
                """, size: size)
                var found: Element?
                screen.runtime.root.forEachDescendant { if $0.kind == .textField { found = $0 } }
                let field = try XCTUnwrap(found), layout = FieldLayout(field, screen.type, field: nil, texts: screen.painter.texts)
                XCTAssertEqual(layout.overflow, 0, "\(width) \(padding)")
                XCTAssertEqual(Double(field.frame.height), max(28, Double(layout.block.lines) * layout.block.height + 12), "\(width) \(padding)")
            }
        }
    }

    func testTheCaretStaysInViewAfterTrailingSpaces() throws {
        prepareDesktopText()
        for (kind, text, rightToLeft) in [("TextField", "a line that is longer than its field     ", false), ("TextField", "one     ", true), ("SearchField", "one     ", true)] {
            let size = CGSize(width: 200, height: 40)
            let screen = try make("state note = \"\"\nVStack { \(kind)(\"Note\", text: $note).id(\"note\").frame(width: 160) }", size: size, rightToLeft: rightToLeft)
            var focused: Field?
            screen.onFieldSync = { field, _ in focused = field }
            screen.frame(size, scale: 1, time: 0)
            XCTAssertTrue(screen.focus(on: "note"))
            screen.type(text)
            let field = try XCTUnwrap(focused), layout = FieldLayout(try XCTUnwrap(field.element), screen.type, field: field, texts: screen.painter.texts)
            XCTAssertEqual(field.edit.caret, text.count)
            XCTAssertGreaterThan(layout.caret(field.edit.caret).minX, layout.caret(field.edit.caret - 1).minX)
            XCTAssertLessThanOrEqual(layout.caret(field.edit.caret).maxX, layout.area.maxX, kind)
        }
    }

    func testSelectedSpacesAtTheEndOfALineAreHighlighted() throws {
        for (note, options) in [("hi     ", ""), ("     ", ""), ("hi     ", ".lineLimit(3)"), ("שלום     ", ""), ("שלום hi     ", ""), ("hi שלום     ", "")] {
            let (screen, field) = try noteScreen(note, options)
            let layout = FieldLayout(try XCTUnwrap(field.element), screen.type, field: field, texts: screen.painter.texts)
            func check(_ range: Range<Int>) throws {
                let edges = [layout.caret(range.lowerBound).minX, layout.caret(range.upperBound).minX].sorted(), rects = layout.rects(range)
                XCTAssertEqual(rects.count, 1, "\(note) \(range)")
                let rect = try XCTUnwrap(rects.first)
                XCTAssertGreaterThan(rect.width, CGFloat(range.count) * 2, "\(note) \(range)")
                XCTAssertEqual(rect.minX, edges[0], accuracy: 0.01, "\(note) \(range)")
                XCTAssertEqual(rect.maxX, edges[1], accuracy: 0.01, "\(note) \(range)")
            }
            let end = note.utf16.count
            for space in end - 5..<end { try check(space..<space + 1) }
            try check(end - 5..<end)
        }
    }

    func testTheCaretStaysInViewAfterSpacesBehindRightToLeftText() throws {
        prepareDesktopText()
        for (kind, rightToLeft) in [("TextField", false), ("TextField", true), ("SearchField", false), ("SearchField", true)] {
            for word in ["שלום", "مرحبا", String(repeating: "שלום ", count: 12) + "עולם"] {
                let size = CGSize(width: 200, height: 40)
                let screen = try open("state note = \"\"\nVStack { \(kind)(\"Note\", text: $note).id(\"note\").frame(width: 160) }", size: size, rightToLeft: rightToLeft)
                XCTAssertTrue(screen.focus(on: "note"))
                screen.type(word)
                let field = try XCTUnwrap(screen.painter.field), element = try XCTUnwrap(field.element), name = "\(kind) \(rightToLeft) \(word)"
                func layout() -> FieldLayout { FieldLayout(element, screen.type, field: field, texts: screen.painter.texts) }
                func check(_ step: String) {
                    let shown = layout(), caret = shown.caret(field.edit.caret)
                    XCTAssertGreaterThanOrEqual(caret.minX, shown.area.minX - 0.01, "\(name) \(step)")
                    XCTAssertLessThanOrEqual(caret.maxX, shown.area.maxX + 0.01, "\(name) \(step)")
                }
                check("word")
                for count in 1...4 {
                    screen.type(" ")
                    check("\(count) spaces")
                    XCTAssertLessThan(layout().caret(field.edit.caret).minX, layout().caret(field.edit.caret - 1).minX, name)
                }
                screen.key("home", modifiers: 0)
                check("home")
                screen.key("end", modifiers: 0)
                check("end")
                for _ in 1...4 { screen.key("backspace", modifiers: 0) }
                XCTAssertEqual(field.edit.text, word)
                check("backspace")
            }
        }
    }

    func testTheCaretOfAGrowingFieldStaysInViewAfterSpacesAtTheEndOfALine() throws {
        prepareDesktopText()
        for rightToLeft in [false, true] {
            for word in ["one", "שלום"] {
                let document = try LoomCompiler.compile("state note = \"\"\nVStack { TextField(\"Note\", text: $note).lineLimit(3).id(\"note\").frame(width: 90) }")
                let size = CGSize(width: 100, height: 100), screen = try Screen(document: document, title: "", size: size, state: [:], rightToLeft: rightToLeft)
                screen.frame(size, scale: 1, time: 0)
                XCTAssertTrue(screen.focus(on: "note"))
                screen.type(word)
                let field = try XCTUnwrap(screen.painter.field), element = try XCTUnwrap(field.element)
                for count in 1...30 {
                    screen.type(" ")
                    let layout = FieldLayout(element, screen.type, field: field, texts: screen.painter.texts), caret = layout.caret(field.edit.caret)
                    XCTAssertGreaterThanOrEqual(caret.minX, layout.area.minX - 0.01, "\(rightToLeft) \(word) \(count)")
                    XCTAssertLessThanOrEqual(caret.maxX, layout.area.maxX + 0.01, "\(rightToLeft) \(word) \(count)")
                }
            }
        }
    }

    func testOnlySpacesBehindRightToLeftTextMoveAField() throws {
        prepareDesktopText()
        for (kind, hint, note, options, moves) in [("TextField", "Note", "שלום ", "", true), ("SearchField", "Note", "שלום ", "", true), ("TextField", "Note", "", ".prefix(\"שלום \")", true),
                                                   ("TextField", "Note", "שלום", "", false), ("TextField", "Note", "hi ", "", false), ("TextField", "Note", "hi שלום ", "", false),
                                                   ("TextField", "שלום ", "", "", false), ("SearchField", "שלום ", "", "", false),
                                                   ("TextField", "שלום עולם שלום עולם שלום עולם", "", ".placeholderLines(3)", false)] {
            let document = try LoomCompiler.compile("state note = \"\(note)\"\nVStack { \(kind)(\"\(hint)\", text: $note)\(options).id(\"note\").frame(width: 160) }")
            let size = CGSize(width: 200, height: 80), screen = try Screen(document: document, title: "", size: size, state: [:])
            screen.frame(size, scale: 1, time: 0)
            XCTAssertTrue(screen.focus(on: "note"))
            let field = try XCTUnwrap(screen.painter.field), layout = FieldLayout(try XCTUnwrap(field.element), screen.type, field: field, texts: screen.painter.texts)
            XCTAssertEqual(layout.lead(0) > Double(layout.area.minX) + 1, moves, "\(kind) \(hint) \(note) \(options)")
            XCTAssertGreaterThanOrEqual(layout.caret(field.edit.caret).minX, layout.area.minX - 0.01, "\(kind) \(hint) \(note) \(options)")
        }
    }

    func testTheCaretStaysInViewWhenTheFieldChangesItsSize() throws {
        prepareDesktopText()
        for lines in [1, 3] {
            let screen = try make("""
            state note = "a line that is longer than its field"
            HStack(alignment: .top) {
                TextField("Note", text: $note).lineLimit(\(lines)).id("note").frame(height: 40).fillWidth()
                if count(note) > 40 { Rect().frame(width: 60, height: 40) }
            }
            """, size: CGSize(width: 200, height: 40))
            var focused: Field?
            screen.onFieldSync = { field, _ in focused = field }
            screen.frame(CGSize(width: 200, height: 40), scale: 1, time: 0)
            XCTAssertTrue(screen.focus(on: "note"))
            let field = try XCTUnwrap(focused), element = try XCTUnwrap(field.element)
            func check(_ step: String, width: CGFloat) {
                screen.frame(CGSize(width: width, height: 40), scale: 1, time: 0)
                let layout = FieldLayout(element, screen.type, field: field, texts: screen.painter.texts), caret = layout.caret(field.edit.caret)
                XCTAssertTrue(layout.area.insetBy(dx: -1, dy: 0).contains(caret), "\(step): \(caret) in \(layout.area)")
            }
            check("focus", width: 200)
            screen.type("12345")
            check("a button beside the field", width: 200)
            check("a narrow window", width: 150)
            screen.key("home", modifiers: 0)
            check("the first letter", width: 100)
            screen.key("end", modifiers: 0)
            check("a wide window", width: 600)
            XCTAssertEqual(field.shift, 0)
            XCTAssertEqual(field.scroll, 0)
        }
    }

    func testTheCaretStaysInViewWhenTheFieldChangesItsLook() throws {
        prepareDesktopText()
        let size = CGSize(width: 120, height: 40)
        for (options, rightToLeft) in [(".secure(!changed)", false), (".padding(leading: changed ? 60 : 8)", false), (".padding(leading: changed ? 60 : 8)", true), (".font(changed ? 24 : 13)", false)] {
            let screen = try make("""
            state note = "correct horse battery staple"
            state changed = false
            on change { changed = true }
            VStack { TextField("Note", text: $note)\(options).id("note").frame(width: 120, height: 40) }
            """, size: size, rightToLeft: rightToLeft)
            var focused: Field?
            screen.onFieldSync = { field, _ in focused = field }
            screen.frame(size, scale: 1, time: 0)
            XCTAssertTrue(screen.focus(on: "note"))
            screen.key("end", modifiers: 0)
            screen.frame(size, scale: 1, time: 0)
            let field = try XCTUnwrap(focused)
            func layout() throws -> FieldLayout { FieldLayout(try XCTUnwrap(field.element), screen.type, field: field, texts: screen.painter.texts) }
            let before = try layout().sizes
            screen.send("change")
            screen.frame(size, scale: 1, time: 0)
            let after = try layout(), caret = after.caret(field.edit.caret)
            XCTAssertNotEqual(after.sizes, before, options)
            XCTAssertTrue(after.area.insetBy(dx: -1, dy: 0).contains(CGPoint(x: caret.midX, y: caret.midY)), "\(options): \(caret) in \(after.area)")
        }
    }

    func testAScrolledFieldStaysWhereItIs() throws {
        let (screen, field) = try noteScreen((1...12).map(String.init).joined(separator: "\\n"), ".lineLimit(3).frame(height: 60)")
        let size = CGSize(width: 300, height: 400)
        screen.key("end", modifiers: 2)
        screen.frame(size, scale: 1, time: 0)
        let bottom = field.scroll, caret = try XCTUnwrap(screen.caret(field.session, field.edit.selection))
        screen.scroll(CGPoint(x: caret.midX, y: caret.midY), dx: 0, dy: 40, precise: true)
        XCTAssertEqual(field.scroll, bottom - 40)
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(field.scroll, bottom - 40)
    }

    func testARightToLeftFieldStartsAtTheRight() throws {
        prepareDesktopText()
        for (options, start) in [("", 10.0), (".lineLimit(3)", 10), (".padding(leading: 30)", 30), (".padding(trailing: 30)", 10)] {
            let size = CGSize(width: 200, height: 40)
            let screen = try make("state note = \"one\"\nVStack { TextField(\"Note\", text: $note)\(options).background(.surface).id(\"note\").frame(width: 160) }", size: size, rightToLeft: true)
            var focused: Field?
            screen.onFieldSync = { field, _ in focused = field }
            screen.frame(size, scale: 1, time: 0)
            XCTAssertTrue(screen.focus(on: "note"))
            let field = try XCTUnwrap(focused), element = try XCTUnwrap(field.element)
            func caret() -> CGRect { FieldLayout(element, screen.type, field: field, texts: screen.painter.texts).caret(field.edit.caret) }
            XCTAssertEqual(caret().maxX, 160 - start, accuracy: 1, options)
            screen.key("home", modifiers: 0)
            XCTAssertGreaterThan(caret().minX, 80, options)
            screen.down(CGPoint(x: 20 + caret().minX, y: 20), button: 0, clicks: 1, modifiers: 0)
            XCTAssertEqual(field.edit.caret, 0, options)
            field.edit.select(0..<3)
            screen.key("backspace", modifiers: 0)
            XCTAssertEqual(caret().maxX, 160 - start, accuracy: 1, options)
        }
    }

    func testAParagraphStartsAtTheEdgeOfItsLanguageAndTheArrowsFollowIt() throws {
        prepareDesktopText()
        let document = try LoomCompiler.compile("state note = \"\"\nVStack { TextField(\"Note\", text: $note).lineLimit(4).background(.surface).id(\"note\").frame(width: 160) }")
        let size = CGSize(width: 200, height: 120), screen = try Screen(document: document, title: "", size: size, state: [:])
        screen.frame(size, scale: 1, time: 0)
        XCTAssertTrue(screen.focus(on: "note"))
        screen.type("שלום\nabc\nמה")
        screen.frame(size, scale: 1, time: 0.1)
        let field = try XCTUnwrap(screen.painter.field), element = try XCTUnwrap(field.element)
        func layout() -> FieldLayout { FieldLayout(element, screen.type, field: field, texts: screen.painter.texts) }
        func x(_ offset: Int) -> CGFloat { layout().caret(offset).minX }
        XCTAssertEqual(x(0), 149, accuracy: 1.5)
        XCTAssertLessThan(x(4), x(1))
        XCTAssertEqual(x(5), 10, accuracy: 1.5)
        XCTAssertEqual(x(9), 149, accuracy: 1.5)
        XCTAssertEqual(field.edit.caret, 11)
        screen.key("left", modifiers: 0)
        XCTAssertEqual(field.edit.caret, 11)
        screen.key("right", modifiers: 0)
        XCTAssertEqual(field.edit.caret, 10)
        screen.key("right", modifiers: 1)
        XCTAssertEqual(field.edit.selection, 9..<10)
        let selected = try XCTUnwrap(layout().rects(9..<10).first)
        XCTAssertEqual(selected.minX, x(10), accuracy: 0.6)
        XCTAssertEqual(selected.maxX, 151, accuracy: 1.5)
        field.edit.place(6)
        screen.key("left", modifiers: 0)
        XCTAssertEqual(field.edit.caret, 5)
    }

    private func directionScreen(_ text: String, _ kind: String = "TextField", _ modifiers: String = "", width: Double = 300, rightToLeft: Bool = false) throws -> (Screen, Field) {
        prepareDesktopText()
        let document = try LoomCompiler.compile("state note = \"\"\nVStack { \(kind)(\"Note\", text: $note)\(modifiers).id(\"note\").frame(width: \(width)) }")
        let size = CGSize(width: width + 40, height: 240), screen = try Screen(document: document, title: "", size: size, state: ["note": .string(text)], rightToLeft: rightToLeft)
        screen.frame(size, scale: 1, time: 0)
        XCTAssertTrue(screen.focus(on: "note"))
        screen.frame(size, scale: 1, time: 0.1)
        return (screen, try XCTUnwrap(screen.painter.field))
    }

    private func caret(_ screen: Screen, _ field: Field) throws -> CGRect {
        FieldLayout(try XCTUnwrap(field.element), screen.type, field: field, texts: screen.painter.texts).caret(field.edit.caret)
    }

    func testASearchTextStartsAtTheEdgeItsFirstLetterAsksFor() throws {
        for rightToLeft in [false, true] {
            for (kind, text, startsRight) in [("SearchField", "שלום", true), ("SearchField", "مرحبا", true), ("SearchField", "سلام hi", true), ("SearchField", "12 שלום", true),
                                              ("SearchField", "hello", false), ("SearchField", "hi שלום", false), ("SearchField", "123", false),
                                              ("TextField", "שלום", rightToLeft), ("TextField", "hello", rightToLeft)] {
                let (screen, field) = try directionScreen("", kind, rightToLeft: rightToLeft), name = "\(kind) \(text) \(rightToLeft)"
                let element = try XCTUnwrap(field.element)
                XCTAssertEqual(try caret(screen, field).midX > element.frame.width / 2, rightToLeft, name)
                for letter in text { screen.type(String(letter)) }
                screen.frame(CGSize(width: 340, height: 240), scale: 1, time: 0.2)
                let layout = FieldLayout(element, screen.type, field: field, texts: screen.painter.texts), rects = layout.rects(0..<field.edit.length)
                XCTAssertEqual(field.edit.text, text)
                if startsRight {
                    XCTAssertEqual(try XCTUnwrap(rects.map(\.maxX).max()), layout.area.maxX, accuracy: 3, name)
                } else {
                    XCTAssertEqual(try XCTUnwrap(rects.map(\.minX).min()), layout.area.minX, accuracy: 3, name)
                }
            }
        }
    }

    func testTheCaretThePointerAndMarkedTextFollowASearchTextToTheRight() throws {
        let (screen, field) = try directionScreen("", "SearchField"), element = try XCTUnwrap(field.element)
        func layout() -> FieldLayout { FieldLayout(element, screen.type, field: field, texts: screen.painter.texts) }
        func x(_ offset: Int) -> CGFloat { layout().caret(offset).minX }
        let area = layout().area, line = layout().caret(0).midY
        func at(_ x: CGFloat) -> CGPoint { screen.window(element).apply(CGPoint(x: x, y: line)) }
        XCTAssertEqual(x(0), area.minX, accuracy: 3)
        screen.type("שלום")
        XCTAssertEqual(x(0), area.maxX, accuracy: 3)
        XCTAssertLessThan(x(4), x(0) - 10)
        let behind = at(x(4) - 20)
        screen.down(at(area.maxX - 1), button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(field.edit.caret, 0)
        screen.move(behind, held: true)
        screen.up(behind, button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(field.edit.selected, "שלום")
        XCTAssertEqual(try XCTUnwrap(layout().rects(field.edit.selection).first).maxX, area.maxX, accuracy: 3)
        screen.key("end", modifiers: 0)
        screen.edit(1, session: field.session, range: nil, text: "ab", selected: nil)
        XCTAssertEqual(field.edit.marked, 4..<6)
        XCTAssertEqual(x(0), area.maxX, accuracy: 3)
        XCTAssertLessThan(try XCTUnwrap(layout().rects(4..<6).first).maxX, x(1))
        screen.edit(2, session: field.session, range: nil, text: "", selected: nil)
        XCTAssertEqual(x(0), area.maxX, accuracy: 3)
        field.edit.select(0..<6)
        screen.key("backspace", modifiers: 0)
        XCTAssertEqual(field.edit.text, "")
        XCTAssertEqual(x(0), area.minX, accuracy: 3)
        screen.edit(1, session: field.session, range: nil, text: "של", selected: nil)
        XCTAssertEqual(try XCTUnwrap(layout().rects(0..<2).first).minX, area.minX, accuracy: 3)
        screen.edit(2, session: field.session, range: nil, text: "", selected: nil)
        XCTAssertEqual(try XCTUnwrap(layout().rects(0..<2).first).maxX, area.maxX, accuracy: 3)
        field.edit.select(0..<2)
        screen.edit(1, session: field.session, range: nil, text: "ab", selected: nil)
        XCTAssertEqual(x(0), area.minX, accuracy: 3)
        screen.key("backspace", modifiers: 0)
        XCTAssertEqual(field.edit.text, "")
        screen.type("של" + String(repeating: " שלום", count: 20))
        XCTAssertGreaterThan(layout().textWidth, Double(area.width))
        XCTAssertEqual(x(field.edit.length), area.minX, accuracy: 3)
        screen.key("home", modifiers: 0)
        XCTAssertEqual(x(0), area.maxX, accuracy: 3)
        field.edit.select(0..<field.edit.length)
        screen.type("hi")
        XCTAssertEqual(x(0), area.minX, accuracy: 3)
    }

    func testTheArrowsFollowWhatIsSeenInATextOfTwoDirections() throws {
        for kind in ["TextField", "SearchField"] {
            for (text, startsRight) in [("Meet שלום כהן at 10:30 ok", false), ("שלום לכולם", true), ("سلام دوستان", true), ("שלום David, 10:30 (חדר 5)", true), ("Hello שלום", false), ("a 👨‍👩‍👧 ב", false), ("plain text", false)] {
                let (screen, field) = try directionScreen(text, kind)
                func press(_ name: String, _ modifiers: UInt32 = 0) throws -> CGFloat {
                    screen.key(name, modifiers: modifiers)
                    return try caret(screen, field).minX
                }
                field.edit.place(startsRight ? field.edit.length : 0)
                var places = [try caret(screen, field).minX], offsets = [field.edit.caret]
                while places.count < 60 {
                    let x = try press("right")
                    guard field.edit.caret != offsets.last else { break }
                    places.append(x)
                    offsets.append(field.edit.caret)
                }
                XCTAssertEqual(field.edit.caret, startsRight ? 0 : field.edit.length, text)
                XCTAssertTrue(zip(places, places.dropFirst()).allSatisfy { $0 < $1 }, "\(text) \(places)")
                XCTAssertEqual(places.count, text.count + 1, text)
                for x in places.dropLast().reversed() { XCTAssertEqual(try press("left"), x, accuracy: 0.6, text) }
                XCTAssertEqual(field.edit.caret, offsets[0], text)
                _ = try press("right", 1)
                XCTAssertEqual(field.edit.selection, min(offsets[0], offsets[1])..<max(offsets[0], offsets[1]), text)
                _ = try press("right")
                XCTAssertEqual(field.edit.caret, startsRight ? field.edit.selection.lowerBound : field.edit.selection.upperBound, text)
            }
        }
    }

    func testTheArrowsGoOnInTheNextLineOfATextOfTwoDirections() throws {
        for (text, forward) in [("שלום לכולם זו הודעה ארוכה with English inside שנמשכת", "left"), ("A long message שלום לכולם זו הודעה that goes on", "right")] {
            let (screen, field) = try directionScreen(text, "TextField", ".lineLimit(8)", width: 130)
            field.edit.place(0)
            var seen: [(line: CGFloat, x: CGFloat)] = [], last = -1
            while field.edit.caret != last, seen.count < 90 {
                let place = try caret(screen, field)
                seen.append((place.minY, place.minX))
                last = field.edit.caret
                screen.key(forward, modifiers: 0)
            }
            XCTAssertEqual(field.edit.caret, field.edit.length, text)
            XCTAssertGreaterThan(Set(seen.map(\.line)).count, 2, text)
            for (a, b) in zip(seen, seen.dropFirst().dropLast()) {
                XCTAssertTrue(b.line > a.line || b.line == a.line && (forward == "right" ? b.x > a.x : b.x < a.x), "\(text) \(a) \(b)")
            }
            screen.key(forward == "right" ? "left" : "right", modifiers: 0)
            XCTAssertLessThan(field.edit.caret, field.edit.length, text)
        }
    }

    func testTheCaretStaysBesideTheTypedTextBeforeAWordOfTheOtherDirection() throws {
        let (screen, field) = try directionScreen("Meet שלום at")
        field.edit.place(0)
        for _ in 0..<5 { screen.key("right", modifiers: 0) }
        let before = try caret(screen, field).minX
        screen.type("x")
        XCTAssertEqual(field.edit.text, "Meet xשלום at")
        let typed = try caret(screen, field).minX
        XCTAssertEqual(typed, before + 9, accuracy: 6)
        screen.key("right", modifiers: 0)
        XCTAssertEqual(field.edit.caret, 9)
        XCTAssertEqual(try caret(screen, field).minX, typed + 9, accuracy: 9)
    }

    func testAnArrowAfterAClickStartsWhereTheClickWas() throws {
        let (screen, field) = try directionScreen("Meet שלום at 10:30")
        let area = try XCTUnwrap(field.element), text = try caret(screen, field)
        let window = screen.window(area)
        for x in stride(from: 12.0, to: 110, by: 3) {
            let p = window.apply(CGPoint(x: x, y: Double(text.midY)))
            screen.click(p)
            let clicked = try caret(screen, field).minX
            screen.key("right", modifiers: 0)
            let moved = try caret(screen, field).minX
            XCTAssertGreaterThan(moved, clicked, "\(x)")
            XCTAssertLessThan(moved, clicked + 20, "\(x)")
        }
    }

    func testTheArrowsPassMarksAndLigatures() throws {
        for (text, startsRight) in [("سلام لا أعرف", true), ("می\u{200C}روم خانه", true), ("a \u{200E}שלום\u{200E} b", false), ("say لا\u{200F} ok", false)] {
            let (screen, field) = try directionScreen(text)
            for (name, end) in [("right", startsRight ? 0 : text.utf16.count), ("left", startsRight ? text.utf16.count : 0)] {
                field.edit.place(text.utf16.count - end)
                var places = [try caret(screen, field).minX], last = -1
                while field.edit.caret != last, places.count < 40 {
                    last = field.edit.caret
                    screen.key(name, modifiers: 0)
                    if field.edit.caret != last { places.append(try caret(screen, field).minX) }
                }
                XCTAssertEqual(field.edit.caret, end, "\(text) \(name)")
                XCTAssertGreaterThan(places.count, text.count - 3, text)
                XCTAssertTrue(zip(places, places.dropFirst()).allSatisfy { name == "right" ? $0 < $1 : $0 > $1 }, "\(text) \(name) \(places)")
            }
        }
    }

    func testTheArrowsStayBetweenThePrefixAndTheSuffix() throws {
        for modifiers in ["", ".lineLimit(3)"] {
            let text = "Meet שלום at"
            let (screen, field) = try directionScreen(text, "TextField", ".prefix(\"שם: \").suffix(\" ok\")\(modifiers)")
            field.edit.place(0)
            var offsets: Set<Int> = [0], places = [try caret(screen, field).minX]
            for name in ["left", "right"] {
                for _ in 0..<20 {
                    screen.key(name, modifiers: 0)
                    offsets.insert(field.edit.caret)
                    places.append(try caret(screen, field).minX)
                }
            }
            XCTAssertEqual(offsets.count, text.count + 1)
            XCTAssertEqual(Set(places.map { ($0 * 4).rounded() }).count, text.count + 1)
        }
    }

    func testADropBesideAWordOfTheOtherDirectionIsShownWhereThePointerIs() throws {
        let (screen, field) = try directionScreen("Meet שלום at 10:30")
        field.edit.place(0)
        for _ in 0..<5 { screen.key("right", modifiers: 0) }
        XCTAssertEqual(field.edit.caret, 5)
        let layout = FieldLayout(try XCTUnwrap(field.element), screen.type, field: field, texts: screen.painter.texts)
        let drop = layout.caret(5, at: FieldSpot(offset: 5, line: 0, isAtGlyph: true))
        XCTAssertGreaterThan(drop.minX, layout.caret(5).minX + 10)
    }

    func testWordStepsFollowTheDirectionOfAOneLineField() throws {
        let (screen, field) = try directionScreen("שלום לכולם")
        field.edit.place(0)
        screen.key("left", modifiers: 18)
        XCTAssertEqual(field.edit.caret, LoomSystem.current == .windows ? 5 : 4)
        screen.key("right", modifiers: 18)
        XCTAssertEqual(field.edit.caret, 0)
    }

    func testAWordGoesWithTheSpaceBehindItOnWindowsOnly() throws {
        let windows = LoomSystem.current == .windows, (screen, field) = try noteScreen("one two three", kind: "SearchField")
        field.edit.place(0)
        screen.key("right", modifiers: 18)
        XCTAssertEqual(field.edit.caret, windows ? 4 : 3)
        screen.key("right", modifiers: 19)
        XCTAssertEqual(field.edit.selected, windows ? "two " : " two")
        field.edit.place(0)
        screen.key("delete", modifiers: 18)
        XCTAssertEqual(field.edit.text, windows ? "two three" : " two three")
        screen.key("z", modifiers: 16)
        XCTAssertEqual(field.edit.text, "one two three")
    }

    private func stepsStrayingFromWhatIsSeen(_ screen: Screen, _ field: Field) throws -> [String] {
        let text = field.edit.text, offsets = (text.indices + [text.endIndex]).map { $0.utf16Offset(in: text) }
        func seen(_ offset: Int) throws -> CGRect {
            field.place(FieldSpot(offset: offset, line: 0))
            return try caret(screen, field)
        }
        let places = try offsets.map(seen)
        var strayed: [String] = []
        for offset in offsets {
            for (name, way) in [("left", -1.0), ("right", 1.0)] {
                let from = try seen(offset)
                screen.key(name, modifiers: 0)
                let to = try caret(screen, field)
                guard field.edit.caret != offset else { continue }
                let onward = abs(to.minY - from.minY) < 1
                    ? (to.minX - from.minX) * way > 0
                    : abs(to.minY - from.minY) < from.height * 1.6 && places.allSatisfy { abs($0.minY - from.minY) >= 1 || ($0.minX - from.minX) * way < 1 }
                if !onward { strayed.append("\(offset) \(name) \(field.edit.caret)") }
            }
        }
        return strayed
    }

    func testPageSelectionCoversVisibleLinesAndKeepsTheColumn() throws {
        let (screen, field) = try directionScreen(String(repeating: "abcd\n", count: 20), "TextField", ".lineLimit(5)")
        field.edit.place(2)
        screen.key("pagedown", modifiers: 1)
        XCTAssertGreaterThan(field.edit.caret, 7)
        XCTAssertLessThan(field.edit.caret, 27)
        XCTAssertEqual(field.edit.caret % 5, 2)
        XCTAssertEqual(field.edit.anchor, 2)
        screen.key("pageup", modifiers: 1)
        XCTAssertEqual(field.edit.selection, 2..<2)
    }

    func testTheArrowsStayInLinesThatEndWithReturn() throws {
        let (screen, field) = try directionScreen("שלום לכולם\nab שלום cd\r\nworld שלום\u{2028}a\tשלום\tb\n\nשלום", "TextField", ".lineLimit(8)")
        XCTAssertEqual(try stepsStrayingFromWhatIsSeen(screen, field), [])
    }

    func testTheArrowsPassSpacesThatHangOverTheEndOfALine() throws {
        let (screen, field) = try directionScreen("ab שלום                              cd ef", "TextField", ".lineLimit(8)", width: 130)
        for (name, from, end) in [("right", 0, field.edit.length), ("left", field.edit.length, 0)] {
            field.place(FieldSpot(offset: from, line: 0))
            for _ in 0..<80 { screen.key(name, modifiers: 0) }
            XCTAssertEqual(field.edit.caret, end, name)
        }
    }

    private struct Seen: Equatable, CustomStringConvertible {
        let offset: Int, x: Int, y: Int
        var description: String { "\(offset)@\(x),\(y)" }
        func isSpot(of other: Seen) -> Bool { y == other.y && abs(x - other.x) <= 1 }
    }

    private func seen(_ screen: Screen, _ field: Field) throws -> Seen {
        let layout = FieldLayout(try XCTUnwrap(field.element), screen.type, field: field, texts: screen.painter.texts)
        let caret = layout.caret(field.edit.caret)
        return Seen(offset: field.edit.caret, x: Int(((Double(caret.minX) - layout.left) * 2).rounded()), y: Int((Double(caret.minY) - layout.top).rounded()))
    }

    private func walk(_ screen: Screen, _ field: Field, _ name: String) throws -> [Seen] {
        var found = [try seen(screen, field)]
        while found.count <= field.edit.text.count + 2 {
            screen.key(name, modifiers: 0)
            let next = try seen(screen, field)
            if next == found.last { break }
            found.append(next)
        }
        return found
    }

    private func faultsOfWalks(_ screen: Screen, _ field: Field, fromEveryPlace: Bool, plain: Bool = true) throws -> String? {
        let text = field.edit.text
        let offsets = (text.indices + [text.endIndex]).map { $0.utf16Offset(in: text) }
        func stand(_ offset: Int) { field.place(FieldSpot(offset: offset, line: .max)) }
        stand(0)
        _ = try walk(screen, field, "left")
        let right = try walk(screen, field, "right")
        let left = try walk(screen, field, "left")
        if right.count > text.count + 1 { return "right does not end: \(right.prefix(12))" }
        if left != right.reversed() { return "left is not right backwards: \(right.prefix(40)) / \(left.prefix(40))" }
        if Set(right.map(\.offset)).count != right.count { return "a place twice: \(right)" }
        var lines: [Int] = []
        for (a, b) in zip(right, right.dropFirst()) where a.y == b.y && b.x < a.x { return "right goes left: \(a) \(b)" }
        for place in right where lines.last != place.y { lines.append(place.y) }
        if Set(lines).count != lines.count { return "a line is left and entered again: \(right)" }
        let marks: Set<Character> = ["\u{200C}", "\u{200E}", "\u{200F}"]
        for offset in offsets {
            stand(offset)
            let spot = try seen(screen, field)
            let isBeforeAMark = offset < field.edit.length && marks.contains(text[text.utf16.index(text.startIndex, offsetBy: offset)])
            if !isBeforeAMark, !right.contains(where: { $0.isSpot(of: spot) }) { return "\(spot) is passed by: \(right)" }
            guard fromEveryPlace else { continue }
            for (name, end) in [("right", right[right.count - 1]), ("left", right[0])] {
                stand(offset)
                let last = try walk(screen, field, name)
                if !last[last.count - 1].isSpot(of: end) { return "\(name) from \(offset) ends at \(last[last.count - 1]), not \(end)" }
            }
        }
        let starts = [0] + text.indices.filter { text[$0].isNewline }.map { text.utf8.distance(from: text.startIndex, to: text.index(after: $0)) }
        let directions = Set(LoomTextDirection.lines(text, starts: starts))
        if plain, directions == [LoomTextDirection.startsRightToLeft(text)], Set([right[0].offset, right[right.count - 1].offset]) != [0, field.edit.length], right.count > 1 {
            return "does not end at the ends of the text: \(right)"
        }
        return nil
    }

    func testAClickGoesToThePlaceNearestToItWhereTheDirectionTurns() throws {
        for (text, width) in [("אbc", 300.0), (" aא", 90), ("abc שלום def", 300), ("שלום 12 (abc)", 300)] {
            let (screen, field) = try directionScreen(text, width: width)
            func layout() throws -> FieldLayout { FieldLayout(try XCTUnwrap(field.element), screen.type, field: field, texts: screen.painter.texts) }
            for offset in 0...field.edit.length {
                field.place(FieldSpot(offset: offset, line: .max))
                let caret = try layout().caret(field.edit.caret)
                for x in [caret.minX - 0.4, caret.minX + 0.4] {
                    field.place(try layout().spot(CGPoint(x: x, y: caret.midY)))
                    XCTAssertEqual(try layout().caret(field.edit.caret).minX, caret.minX, accuracy: 1, "\(text) \(offset) \(x)")
                }
            }
        }
    }

    func testADoubleClickOnEitherLetterOfALigatureTakesItsWord() throws {
        let (screen, field) = try directionScreen("لا ", width: 130)
        let layout = FieldLayout(try XCTUnwrap(field.element), screen.type, field: field, texts: screen.painter.texts)
        for letter in 0..<2 {
            for rect in layout.rects(letter..<letter + 1) {
                XCTAssertEqual(field.unit(2, at: layout.character(under: CGPoint(x: rect.midX, y: rect.midY))), 0..<2, "letter \(letter)")
            }
        }
    }

    func testEndStaysOnALineThatEndsWithALineSeparator() throws {
        let (screen, field) = try directionScreen("  \u{2028}א", "TextField", ".font(.system(size: 11, design: .monospaced)).lineLimit(8)", width: 130)
        field.place(FieldSpot(offset: 1, line: .max))
        let line = try caret(screen, field).minY
        screen.key("end", modifiers: 0)
        XCTAssertEqual(field.edit.caret, 2)
        XCTAssertEqual(try caret(screen, field).minY, line)
    }

    func testThePlaceAfterALineEndBelongsToTheNewLine() throws {
        let cases: [(text: String, before: Int, after: Int)] = [
            ("ab\ncd", 2, 3), ("ab\r\ncd", 2, 4), ("ab\rcd", 2, 3), ("ab\u{2028}cd", 2, 3), ("ab\u{2029}cd", 2, 3), ("ab\u{85}cd", 2, 3),
            ("ab\nשלום", 2, 3), ("שלום\nab", 4, 5), ("שלום\r\nעולם", 4, 6), ("مرحبا\u{2028}abc", 5, 6), ("ab\r\nمرحبا", 2, 4),
            ("ab\n\ncd", 2, 3), ("ab\n\ncd", 3, 4), ("ab\r\n\r\ncd", 2, 4), ("שלום\n\nעולם", 4, 5),
            ("ab\n   \ncd", 2, 3), ("ab\r\n   ", 2, 4), ("שלום\r\n   \r\nab", 4, 6), ("ab\n\tcd", 2, 3), ("שלום\r\n\tעולם", 4, 6), ("ab\n \tשלום", 2, 3),
            ("ab\n", 2, 3), ("ab\r\n", 2, 4), ("שלום\n", 4, 5), ("ab\u{2028}", 2, 3), ("\n", 0, 1), ("\r\n", 0, 2),
            ("bc\r\n א\t(\u{200C})         aلا", 2, 4), ("ab\r\n\u{0B}שלום", 2, 4), ("שלום\r\n\u{0C}ab", 4, 6), ("ab\u{2028}\u{2029}cd", 2, 3), ("ab\r\n\u{85}cd", 2, 4)
        ]
        for (text, before, after) in cases {
            for width in [300.0, 130, 60] {
                let (screen, field) = try directionScreen(text, "TextField", ".lineLimit(8)", width: width)
                let layout = FieldLayout(try XCTUnwrap(field.element), screen.type, field: field, texts: screen.painter.texts)
                let name = "\(text.debugDescription) \(before) \(after) \(width)"
                let end = layout.caret(before), start = layout.caret(after), area = layout.area
                XCTAssertGreaterThan(start.minY, end.minY + 1, name)
                for rect in layout.rects(before..<after) { XCTAssertLessThan(rect.midY, start.minY, name) }
                let isRightToLeft = layout.isRightToLeft(at: after)
                if after < field.edit.length, let letter = layout.rects(after..<after + 1).first, start.minY >= CGFloat(layout.top) {
                    let edge = isRightToLeft ? letter.maxX : letter.minX
                    XCTAssertEqual(start.minX, min(edge, area.maxX - 1), accuracy: 1.5, name)
                    XCTAssertEqual(layout.spot(CGPoint(x: isRightToLeft ? edge - 0.1 : edge + 1, y: start.midY)).offset, after, name)
                }
                XCTAssertEqual(layout.spot(CGPoint(x: isRightToLeft ? area.maxX - 0.1 : area.minX + 1, y: start.midY)).offset, after, name)
                XCTAssertNil(try faultsOfWalks(screen, field, fromEveryPlace: true), name)
            }
        }
    }

    func testTheArrowsEndInTextsThatAreHardToWalk() throws {
        let spaces = String(repeating: " ", count: 30)
        for (text, modifiers, width) in [
            ("שלום עולם\(spaces)ואחר כך", ".lineLimit(8)", 130.0), ("مرحبا بكم\(spaces)في العالم", ".lineLimit(8)", 130),
            ("שלום\(spaces)\(spaces)", ".lineLimit(8)", 130), ("\(spaces)\(spaces)שלום", ".lineLimit(8)", 130),
            (spaces, ".lineLimit(8)", 130), (spaces, "", 130), ("     ", "", 300), (" ", "", 300),
            ("שלום a ב c", ".lineLimit(8)", 30), ("שלום a ב c", ".lineLimit(8)", 8), ("שלום a ב c", "", 8), ("ab שלום", ".lineLimit(8)", 4),
            ("שָׁלוֹם עוֹלָם", "", 300), ("שָׁלוֹם עוֹלָם a", ".lineLimit(8)", 60), ("مَرْحَبًا بِكُم", "", 300), ("مَرْحَبًا بِكُم and ٣٤", ".lineLimit(8)", 60),
            ("🇮🇱 שלום 🇺🇸 a 🇩🇪", "", 300), ("🇮🇱🇺🇸🇩🇪🇫🇷שלום", ".lineLimit(8)", 60),
            ("\u{200F}\u{200F}\u{200F}", "", 300), ("\u{200E}\u{200F}\u{200E}", "", 300), ("\u{200F}", ".lineLimit(8)", 300),
            ("\u{202B}\u{202C}\u{2067}\u{2069}", "", 300), ("a\u{200F}\u{200F}b", ".lineLimit(8)", 300), ("\u{200F}שלום\u{200E}\u{200F}", "", 300),
            ("שלום\r\nab\u{2028}\tשלום\t\n\n", ".lineLimit(8)", 300), ("ab\nשלום\ncd", ".lineLimit(8)", 300), ("שלום\nab\nשלום", ".lineLimit(8)", 300),
            ("ab\n\nשלום לכולם זו הודעה\n", ".lineLimit(8)", 90), ("123\nשלום\n456", ".lineLimit(8)", 300), ("bc\r\n\u{2028}א\t(\u{200C})         aلا", ".lineLimit(8)", 130), ("ם\u{2028}  )\ta\tafi", ".lineLimit(8)", 90),
            ("\r שלום\u{2028}  )\ta\tمرحباafi", ".lineLimit(8)", 90)
        ] as [(String, String, Double)] {
            let (screen, field) = try directionScreen(text, "TextField", modifiers, width: width)
            XCTAssertNil(try faultsOfWalks(screen, field, fromEveryPlace: true), "\(text.debugDescription) \(modifiers) \(width)")
        }
    }

    func testTheArrowsGoFromAParagraphToTheNextAsTheFirstOneReads() throws {
        for (text, offsets) in [("ab\nשלום\ncd", [0, 1, 2, 7, 6, 5, 4, 3, 8, 9, 10]), ("שלום\nab", [5, 6, 7, 4, 3, 2, 1, 0])] {
            let (screen, field) = try directionScreen(text, "TextField", ".lineLimit(8)")
            field.place(FieldSpot(offset: offsets[0], line: .max))
            var found = [field.edit.caret]
            for _ in 1..<offsets.count {
                screen.key("right", modifiers: 0)
                found.append(field.edit.caret)
            }
            XCTAssertEqual(found, offsets, text)
            for offset in offsets.reversed().dropFirst() {
                screen.key("left", modifiers: 0)
                XCTAssertEqual(field.edit.caret, offset, text)
            }
        }
    }

    func testTheArrowsEndInLinesAroundTheLongestOneSeen() throws {
        let unit = "😀שלום a "
        for bytes in [4094, 4096, 4097] {
            var text = ""
            while text.utf8.count + unit.utf8.count <= bytes { text += unit }
            while text.utf8.count < bytes { text += "x" }
            XCTAssertEqual(text.utf8.count, bytes)
            let (screen, field) = try directionScreen(text)
            field.edit.place(0)
            for name in ["left", "right", "left"] {
                let found = try walk(screen, field, name)
                XCTAssertLessThanOrEqual(found.count, text.count + 1, "\(bytes) \(name)")
                XCTAssertEqual(Set(found.map(\.offset)).count, found.count, "\(bytes) \(name)")
                XCTAssertTrue(found[found.count - 1].offset == 0 || found[found.count - 1].offset == field.edit.length, "\(bytes) \(name)")
            }
        }
    }

    func testTheArrowsWalkRandomTextsOnceAndBackTheSameWay() throws {
        var state: UInt64 = 100
        func next(_ limit: Int) -> Int {
            state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Int(state >> 33) % limit
        }
        let letters = ["a", "bc", " ", "שלום", "א", "مرحبا", "لا", "12", "٣٤", "(", ")", ".", "-", "👨‍👩‍👧"]
        let rare = ["        ", String(repeating: " ", count: 25), "\t", "\u{200F}", "\u{200E}", "\u{200C}"]
        let breaks = ["\n", "\n", "\n\n", "\r\n", "\u{2028}"]
        let prefixed = ".prefix(\"שם: \").suffix(\" ok\")", suffixed = ".prefix(\"$ \").suffix(\" שח\")"
        prepareDesktopText()
        for (modifiers, width, count) in [("", 300.0, 60), ("", 60, 30), (prefixed, 300, 30), (".lineLimit(8)", 300, 60), (".lineLimit(8)", 130, 90),
                                          (".lineLimit(8)", 45, 60), ("\(prefixed).lineLimit(6)", 150, 40), ("\(suffixed).lineLimit(3)", 90, 40)] {
            let document = try LoomCompiler.compile("state note = \"\"\nVStack { TextField(\"Note\", text: $note)\(modifiers).id(\"note\").frame(width: \(width)) }")
            for _ in 0..<count {
                var text = ""
                for _ in 0..<1 + next(12) {
                    if next(5) == 0 { text += rare[next(rare.count)] }
                    else if modifiers.contains("lineLimit"), next(7) == 0 { text += breaks[next(breaks.count)] }
                    else { text += letters[next(letters.count)] }
                }
                let size = CGSize(width: width + 40, height: 240), screen = try Screen(document: document, title: "", size: size, state: ["note": .string(text)])
                screen.frame(size, scale: 1, time: 0)
                XCTAssertTrue(screen.focus(on: "note"))
                screen.frame(size, scale: 1, time: 0.1)
                let field = try XCTUnwrap(screen.painter.field)
                XCTAssertNil(try faultsOfWalks(screen, field, fromEveryPlace: text.count < 20, plain: !modifiers.contains("prefix"))?.prefix(300), "\(text.debugDescription) \(modifiers) \(width)")
            }
        }
    }

    func testTheCaretPlacesOfALineAreMadeOnceForAllArrowPresses() throws {
        let (screen, field) = try directionScreen("Meet שלום כהן at 10:30")
        field.edit.place(0)
        for _ in 0..<12 { screen.key("right", modifiers: 0) }
        _ = try caret(screen, field)
        let block = FieldLayout(try XCTUnwrap(field.element), screen.type, field: field, texts: screen.painter.texts).block
        XCTAssertEqual(block.caretPlaces.count, 1)
        screen.type("x")
        screen.key("right", modifiers: 0)
        let typed = FieldLayout(try XCTUnwrap(field.element), screen.type, field: field, texts: screen.painter.texts).block
        XCTAssertFalse(typed === block)
        XCTAssertEqual(typed.caretPlaces.count, 1)
    }

    func testAHostSetsTheInsetOfSingleLineFields() throws {
        prepareDesktopText()
        let document = try LoomCompiler.compile("""
        state code = "+44"
        VStack(alignment: .leading, spacing: 0) {
            TextField("", text: $code).id("code").frame(width: 34, height: 28)
            TextField("", text: $code).lineLimit(3).id("note").frame(width: 34, height: 40)
        }
        """)
        for (inset, start) in [(nil, 10.0), (0, 2), (4, 6)] as [(CGFloat?, Double)] {
            let screen = try Screen(document: document, title: "", size: CGSize(width: 100, height: 80), state: [:])
            if let inset { screen.textFieldInset = inset }
            screen.frame(screen.size, scale: 1, time: 0)
            func layout(_ id: String) throws -> FieldLayout {
                FieldLayout(try XCTUnwrap(screen.element(withId: id)), screen.type, field: nil, texts: screen.painter.texts)
            }
            let code = try layout("code"), note = try layout("note")
            XCTAssertEqual(code.left, start)
            XCTAssertEqual(Double(code.area.width), 34 - start * 2)
            XCTAssertEqual(note.left, 10)
            XCTAssertEqual(code.textWidth <= Double(code.area.width), start == 2)
        }
    }

    func testDraggingAfterADoubleClickSelectsWholeWords() throws {
        let (screen, field) = try noteScreen("one two three four")
        let start = try point(screen, field, on: 5)
        for (letter, selected, caret) in [(5, "two", 7), (9, "two three", 13), (6, "two", 7), (1, "one two", 0), (17, "two three four", 18)] {
            let end = try point(screen, field, on: letter)
            screen.click(start)
            screen.down(start, button: 0, clicks: 2, modifiers: 0)
            screen.move(CGPoint(x: 299, y: end.y), held: true)
            screen.move(end, held: true)
            XCTAssertEqual(field.edit.selected, selected)
            XCTAssertEqual(field.edit.caret, caret)
            screen.up(end, button: 0, clicks: 2, modifiers: 0)
            screen.move(start, held: false)
            XCTAssertEqual(field.edit.selected, selected)
        }
    }

    func testADoubleClickSelectsTheWordUnderThePointerInBothDirections() throws {
        for words in [["one", "two"], ["שלום", "עולם"], ["שלום", "abc", "עולם"], ["one", "שלום", "two"]] {
            let (screen, field) = try noteScreen(words.joined(separator: " "))
            let e = try XCTUnwrap(field.element), origin = screen.window(e).bounds(CGRect(origin: .zero, size: e.frame.size)).origin
            var letter = 0
            for word in words {
                for _ in word {
                    let rect = try XCTUnwrap(FieldLayout(e, screen.type, field: field, texts: screen.painter.texts).rects(letter..<letter + 1).first)
                    for part in [0.1, 0.4, 0.6, 0.9] {
                        let p = CGPoint(x: origin.x + rect.minX + rect.width * part, y: origin.y + rect.midY)
                        screen.click(p, clicks: 2)
                        XCTAssertEqual(field.edit.selected, word, "letter \(letter) at \(part)")
                    }
                    letter += 1
                }
                letter += 1
            }
        }
    }

    func testUndoTakesBackTypingAndDeletingInOneStep() throws {
        let (screen, field) = try noteScreen("", ".lineLimit(4)")
        func type(_ text: String) { for letter in text { screen.edit(0, session: field.session, range: nil, text: String(letter), selected: nil) } }
        func press(_ keys: String...) { for key in keys { screen.key(key, modifiers: 0) } }
        func undo() -> String {
            screen.key("z", modifiers: 16)
            return field.edit.text
        }
        type("hello")
        screen.key("enter", modifiers: 1)
        type("you")
        XCTAssertEqual(undo(), "")
        screen.key("z", modifiers: 17)
        XCTAssertEqual(field.edit.text, "hello\nyou")
        type("ng")
        press("left", "right")
        type("er")
        screen.edit(4, session: field.session, range: nil, text: "!!", selected: nil)
        type("ok")
        press("backspace", "backspace", "backspace")
        XCTAssertEqual(field.edit.text, "hello\nyounger!")
        for text in ["hello\nyounger!!ok", "hello\nyounger!!", "hello\nyounger", "hello\nyoung", "hello\nyou", ""] { XCTAssertEqual(undo(), text) }
        type(String(repeating: "a", count: 300))
        XCTAssertEqual(undo(), "")
        type("a")
        screen.key("enter", modifiers: 1)
        type("b")
        XCTAssertEqual(field.edit.text, "a\nb")
        XCTAssertEqual(undo(), "")
        type("abcd")
        screen.key("home", modifiers: 0)
        press("delete", "delete")
        XCTAssertEqual(field.edit.text, "cd")
        XCTAssertEqual(undo(), "abcd")
        screen.key("a", modifiers: 16)
        type("xy")
        XCTAssertEqual(undo(), "abcd")
        XCTAssertEqual(field.edit.selected, "abcd")
    }

    func testATripleClickSelectsTheParagraph() throws {
        let (screen, field) = try noteScreen("one two\\nthree four\\nfive six", ".lineLimit(5)")
        let start = try point(screen, field, on: 10)
        for clicks in 1...3 {
            screen.down(start, button: 0, clicks: clicks, modifiers: 0)
            if clicks < 3 { screen.up(start, button: 0, clicks: clicks, modifiers: 0) }
        }
        XCTAssertEqual(field.edit.selected, "three four\n")
        screen.move(try point(screen, field, on: 21), held: true)
        XCTAssertEqual(field.edit.selected, "three four\nfive six")
        screen.move(try point(screen, field, on: 2), held: true)
        XCTAssertEqual(field.edit.selected, "one two\nthree four\n")
        XCTAssertEqual(field.edit.caret, 0)
    }

    func testATripleClickSelectsAllOfOneLineAndOfAPassword() throws {
        for (note, options) in [("one two three", ""), ("one\\ntwo", ""), ("one two three", ".secure()"), ("one\\ntwo", ".secure().lineLimit(5)")] {
            let (screen, field) = try noteScreen(note, options)
            let start = try point(screen, field, on: 1)
            for clicks in 1...3 { screen.down(start, button: 0, clicks: clicks, modifiers: 0) }
            XCTAssertEqual(field.edit.selection, 0..<field.edit.length, options)
        }
    }

    func testAFieldKeepsScrollingWhileThePointerRestsOutsideIt() throws {
        let size = CGSize(width: 300, height: 400)
        for (note, options, offset) in [((1...40).map(String.init).joined(separator: "\\n"), ".lineLimit(4)", CGPoint(x: 0, y: 20)),
                                        (String(repeating: "long line ", count: 40), "", CGPoint(x: 12, y: 0))] {
            let (screen, field) = try noteScreen(note, options)
            screen.clock.uptime = { 0 }
            screen.key("home", modifiers: 16)
            screen.frame(size, scale: 1, time: 0)
            let e = try XCTUnwrap(field.element), frame = screen.window(e).bounds(CGRect(origin: .zero, size: e.frame.size))
            let start = try point(screen, field, on: 1)
            let outside = CGPoint(x: offset.x > 0 ? frame.maxX + offset.x : start.x, y: offset.y > 0 ? frame.maxY + offset.y : start.y)
            func scrolled() -> Double { field.scroll + field.shift }
            func caret() -> CGRect { FieldLayout(e, screen.type, field: field, texts: screen.painter.texts).caret(field.edit.caret) }
            let box = CGRect(origin: .zero, size: e.frame.size)
            screen.down(start, button: 0, clicks: 1, modifiers: 0)
            screen.move(outside, held: true)
            var last = scrolled(), selected = field.edit.selection.count
            XCTAssertGreaterThan(last, 0)
            for step in 1...4 {
                screen.frame(size, scale: 1, time: Double(step) * 0.06)
                XCTAssertGreaterThan(scrolled(), last, options)
                XCTAssertGreaterThan(field.edit.selection.count, selected, options)
                (last, selected) = (scrolled(), field.edit.selection.count)
            }
            screen.move(start, held: true)
            last = scrolled()
            screen.frame(size, scale: 1, time: 0.4)
            XCTAssertEqual(scrolled(), last, options)
            screen.move(CGPoint(x: offset.x > 0 ? frame.maxX - 12 : start.x, y: offset.y > 0 ? frame.maxY - 2 : start.y), held: true)
            XCTAssertTrue(box.contains(caret()), options)
            last = scrolled()
            screen.frame(size, scale: 1, time: 0.5)
            XCTAssertEqual(scrolled(), last, options)
            screen.key("home", modifiers: 16)
            screen.move(CGPoint(x: outside.x + offset.x * 8, y: outside.y + offset.y * 8), held: true)
            XCTAssertTrue(box.intersects(caret()), options)
            last = scrolled()
            screen.frame(size, scale: 1, time: 0.56)
            XCTAssertGreaterThan(scrolled(), last, options)
            XCTAssertLessThan(scrolled(), last + 50, options)
            screen.up(outside, button: 0, clicks: 1, modifiers: 0)
            last = scrolled()
            screen.frame(size, scale: 1, time: 0.7)
            XCTAssertEqual(scrolled(), last, options)
        }
    }

    func testDraggingPastTheEdgeReachesTheEndOfALineOfTwoDirections() throws {
        for (note, from, to) in [("שלום abc", 286, -12), ("abc שלום", 11, 312)] {
            for options in ["", ".lineLimit(4)"] {
                let (screen, field) = try noteScreen(note, options)
                let caret = try XCTUnwrap(screen.caret(field.session, 0..<0))
                screen.down(CGPoint(x: CGFloat(from), y: caret.midY), button: 0, clicks: 1, modifiers: 0)
                XCTAssertEqual(field.edit.caret, 0, note + options)
                screen.move(CGPoint(x: CGFloat(to), y: caret.midY), held: true)
                XCTAssertEqual(field.edit.selected, note, options)
                screen.up(CGPoint(x: CGFloat(to), y: caret.midY), button: 0, clicks: 1, modifiers: 0)
            }
        }
    }

    func testDraggingIntoTrailingSpacesInARightToLeftFieldSelectsTheCaretRange() throws {
        let (screen, field) = try noteScreen("שלום   ", ".lineLimit(4)")
        let start = try XCTUnwrap(screen.caret(field.session, 3..<3))
        let end = try XCTUnwrap(screen.caret(field.session, 5..<5))
        let from = CGPoint(x: start.minX, y: start.midY)
        let to = CGPoint(x: end.minX, y: end.midY)
        XCTAssertEqual(screen.index(field.session, to), 5)
        screen.down(from, button: 0, clicks: 1, modifiers: 0)
        screen.move(to, held: true)
        XCTAssertEqual(field.edit.selection, 3..<5)
        screen.up(to, button: 0, clicks: 1, modifiers: 0)
    }

    func testARightToLeftFieldScrollsTowardThePointerAndStopsAtItsStart() throws {
        let size = CGSize(width: 300, height: 400)
        for note in [String(repeating: "שלום עולם ", count: 30), String(repeating: "שלום abc עולם 123 def ", count: 14), String(repeating: "שלום abc ", count: 34) + "def"] {
            let (screen, field) = try noteScreen(note)
            screen.clock.uptime = { 0 }
            var time = 0.0
            func path(_ key: String, _ x: CGFloat) throws -> [Double] {
                screen.key(key, modifiers: 16)
                screen.frame(size, scale: 1, time: time)
                let caret = try XCTUnwrap(screen.caret(field.session, field.edit.caret..<field.edit.caret))
                screen.down(CGPoint(x: min(max(caret.midX, 14), 286), y: caret.midY), button: 0, clicks: 1, modifiers: 0)
                screen.move(CGPoint(x: x, y: caret.midY), held: true)
                var path = [field.shift]
                for _ in 0..<200 {
                    time += 0.06
                    screen.frame(size, scale: 1, time: time)
                    path.append(field.shift)
                }
                screen.up(CGPoint(x: x, y: caret.midY), button: 0, clicks: 1, modifiers: 0)
                return path
            }
            let left = try path("home", -12), start = try XCTUnwrap(left.first)
            XCTAssertGreaterThan(start, 1000)
            XCTAssertEqual(left, left.sorted(by: >))
            XCTAssertEqual(left.last, 0)
            XCTAssertEqual(field.edit.selection.upperBound, field.edit.length)
            let right = try path("end", 312)
            XCTAssertEqual(right, right.sorted())
            XCTAssertEqual(try XCTUnwrap(right.last), start, accuracy: 30)
            XCTAssertEqual(field.edit.selection.lowerBound, 0)
            XCTAssertEqual(Set(try path("home", 312)).count, 1)
            XCTAssertLessThan(field.edit.selection.upperBound, 3)
        }
    }

    func testSearchSelectsAndDeletesTheLastWordWithoutSpaces() throws {
        for (prefix, word) in [("", "今天"), ("我们周末去公园", "散步"), ("漢字を", "読む")] {
            let (screen, field) = try noteScreen(prefix + word, kind: "SearchField")
            screen.key("end", modifiers: 0)
            screen.key("left", modifiers: 19)
            XCTAssertEqual(field.edit.selected, word)
            screen.key("left", modifiers: 0)
            screen.key("delete", modifiers: 18)
            XCTAssertEqual(field.edit.text, prefix)
        }
    }

    func testWordsOfALanguageWithoutSpacesAreTakenOneByOne() throws {
        for words in [["เรา", "ไป", "เที่ยว", "ทะเล", "กัน", "ไหม"], ["今天", "很好"], ["カタカナ", "と", "東京"], ["iPhone", "手机", "15"], ["漢字", "를"], ["example.com", "今"]] {
            let text = words.joined(), (screen, field) = try noteScreen("go " + text + ", ok")
            let stops = words.indices.map { 3 + words[...$0].joined().utf16.count }
            field.edit.place(3)
            for stop in stops {
                screen.key("right", modifiers: 18)
                XCTAssertEqual(field.edit.caret, stop, text)
            }
            for stop in stops.dropLast().reversed() + [3, 0] {
                screen.key("left", modifiers: 18)
                XCTAssertEqual(field.edit.caret, stop, text)
            }
            for (word, stop) in zip(words, stops) {
                let letter = try point(screen, field, on: stop - 1)
                for clicks in 1...2 { screen.down(letter, button: 0, clicks: clicks, modifiers: 0) }
                screen.up(letter, button: 0, clicks: 2, modifiers: 0)
                XCTAssertEqual(field.edit.selected, word)
            }
            field.edit.place(stops[words.count - 1])
            screen.key("backspace", modifiers: 18)
            XCTAssertEqual(field.edit.text, "go " + words.dropLast().joined() + ", ok")
        }
    }

    func testAPasswordDoesNotShowItsWords() throws {
        let (screen, field) = try noteScreen("correct horse", ".secure()")
        let bullet = try point(screen, field, on: 3)
        for clicks in 1...2 { screen.down(bullet, button: 0, clicks: clicks, modifiers: 0) }
        XCTAssertEqual(field.edit.selected, "correct horse")
        screen.up(bullet, button: 0, clicks: 2, modifiers: 0)
        screen.key("end", modifiers: 0)
        screen.key("left", modifiers: 18)
        XCTAssertEqual(field.edit.caret, 0)
        screen.key("right", modifiers: 18)
        XCTAssertEqual(field.edit.caret, 13)
        screen.key("backspace", modifiers: 18)
        XCTAssertEqual(field.edit.text, "")
    }

    func testARightClickOnEitherHalfOfASelectedLetterKeepsTheSelection() throws {
        let (screen, field) = try noteScreen("one two")
        for (letter, part, kept) in [(0, 0.25, true), (2, 0.25, true), (2, 0.75, true), (3, 0.25, false), (6, 0.75, false)] {
            field.edit.select(0..<3)
            screen.down(try point(screen, field, on: letter, part), button: 1, clicks: 1, modifiers: 0)
            XCTAssertEqual(field.edit.selected, kept ? "one" : "")
            XCTAssertEqual(screen.openMenu?.enabled.contains(.copy), kept)
            screen.key("escape", modifiers: 0)
        }
    }

    func testAScreenReaderReadsTheEditMenuOfAnEmbeddedScreen() throws {
        let (child, field) = try noteScreen("one two"), size = CGSize(width: 400, height: 460)
        let window = try Screen(document: LoomCompiler.compile("ZStack(alignment: .topLeading) { Media(\"screen:child\").frame(width: 300, height: 400).margin(leading: 100, top: 50) }"),
                                title: "", size: size, state: [:])
        window.embedded = { $0 == "screen:child" ? child : nil }
        window.frame(size, scale: 1, time: 0)
        let page = try XCTUnwrap(window.accessNodes().first)
        XCTAssertEqual(page.label, "Note")
        field.edit.select(0..<3)
        window.down(try point(child, field, on: 1), button: 1, clicks: 1, modifiers: 0)
        let menu = try XCTUnwrap(child.openMenu), nodes = window.accessNodes()
        XCTAssertEqual(nodes.map(\.label), menu.rows.map(\.title))
        XCTAssertEqual(nodes.map(\.role), menu.rows.map { _ in .menuItem })
        XCTAssertEqual(nodes.filter(\.enabled).map(\.label), ["Cut", "Copy", "Paste", "Delete", "Select All"])
        XCTAssertEqual(nodes.first?.frame, menu.rows.first?.frame)
        XCTAssertTrue(child.takes("down", modifiers: 0))
        XCTAssertEqual(window.accessNodes().filter(\.focused).map(\.label), ["Cut"])
        child.perform(page, .edit, value: .nan, text: "x")
        XCTAssertEqual(field.edit.text, "one two")
        for label in ["Undo", "Select All"] {
            XCTAssertNotNil(child.openMenu)
            let node = try XCTUnwrap(nodes.first { $0.label == label })
            node.screen?.perform(node, .press, value: .nan, text: "")
        }
        XCTAssertNil(child.openMenu)
        XCTAssertEqual(field.edit.selected, "one two")
        XCTAssertEqual(window.accessNodes().map(\.label), ["Note"])
        window.down(try point(child, field, on: 1), button: 1, clicks: 1, modifiers: 0)
        XCTAssertNotNil(child.openMenu)
        window.makeWay()
        XCTAssertNil(child.openMenu)
    }

    func testCommandRightStaysAtTheEndOfAWrappedLine() throws {
        let command: UInt32 = 8 | 16
        let text = String(repeating: "é", count: 80)
        let (screen, field) = try noteScreen(text, ".lineLimit(4)")
        screen.key("up", modifiers: command)
        screen.key("end", modifiers: 0)
        let end = field.edit.caret
        XCTAssertGreaterThan(end, 0)
        XCTAssertLessThan(end, field.edit.length)
        let rect = try XCTUnwrap(screen.caret(field.session, end..<end))
        screen.key("up", modifiers: command)
        screen.key("right", modifiers: command)
        XCTAssertEqual(field.edit.caret, end)
        XCTAssertEqual(screen.caret(field.session, end..<end), rect)
        screen.key("backspace", modifiers: command)
        XCTAssertEqual(field.edit.text, (text as NSString).substring(from: end))
    }

    func testWrappedFieldEdgesUseOriginalTextOffsets() throws {
        prepareDesktopText()
        let typesetter = try Typesetter(palette: Palette(file: nil, name: "Day"), images: Images(icons: nil, media: nil))
        for secure in [false, true] {
            let (session, field) = try open("""
            VStack { TextField("Message").secure(\(secure)).lineLimit(5).frame(width: 96) }
            """)
            let element = try XCTUnwrap(field.element)
            let text = String(repeating: secure ? "👩‍👧a" : "éé", count: 48)
            type(text, into: field, session)
            let layout = FieldLayout(element, typesetter, field: field, texts: FieldTexts())
            let block = layout.block
            guard block.lines > 1 else { return XCTFail("Expected wrapped text") }
            let stride = (secure ? "•" : "é").utf8.count
            let firstEnd = text.prefix(block.end(0) / stride).utf16.count
            let lastStart = text.prefix(block.start(block.lines - 1) / stride).utf16.count
            XCTAssertEqual(layout.edge(0, end: true).offset, firstEnd)
            XCTAssertEqual(layout.edge(text.utf16.count, end: false).offset, lastStart)
        }
    }
}
