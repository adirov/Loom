@testable import LoomDesktop
@testable import LoomRenderer
@testable import LoomCore
import XCTest

final class CodeFieldTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 300, height: 120) }
    private var beeps = 0

    override func setUp() {
        super.setUp()
        beeps = 0
        let beep = Screen.beep
        Screen.beep = { [weak self] in self?.beeps += 1 }
        addTeardownBlock { Screen.beep = beep }
    }

    private func open(_ code: String, outside: String = "", rightToLeft: Bool = false) throws -> (screen: Screen, field: Element) {
        let screen = try super.open("""
        state code = "\(code)"
        state name = ""
        state locked = false
        VStack(spacing: 0) {
            CodeField(count: 4, code: $code).id("code").accessibilityLabel("Login code").disabled(locked)
                .onChange { emit("edit", newValue.kind, newValue.code) }.onTap { emit("submit", code) }
            TextField("Name", text: $name).id("name").frame(width: 200, height: 40)
        }\(outside)
        """, rightToLeft: rightToLeft)
        return (screen, try XCTUnwrap(screen.element(withId: "code")))
    }

    private func press(_ keys: String..., in screen: Screen) {
        for key in keys {
            let name = key.split(separator: "+").last.map(String.init) ?? key
            screen.key(name, modifiers: (key.hasPrefix("shift+") ? 1 : 0) | (key.hasPrefix("ctrl+") ? 18 : 0))
        }
    }

    private func type(_ text: String, in screen: Screen) throws { screen.edit(0, session: try XCTUnwrap(screen.rustCodeInput?.field.session ?? screen.painter.field?.session), range: nil, text: text, selected: nil) }

    private func click(_ x: CGFloat, in screen: Screen, _ field: Element, button: UInt32 = 0) {
        let frame = screen.absoluteFrame(field), p = CGPoint(x: frame.minX + x, y: frame.midY)
        screen.click(p, button: button)
    }

    private func cells(_ screen: Screen, _ field: Element) -> String {
        time += 1
        screen.frame(size, scale: 1, time: time)
        if screen.drawsRustPage {
            guard var cells = screen.hostedPage?.observe([.string("codeCells"), .string(field.style.id), .double(time + 1)]) else { return "" }
            return (0..<4).map { _ in cells.byte().map { $0 == .max ? "_" : String($0) } ?? "" }.joined()
        }
        guard let digits = (field.renderObject as? Look)?.digits else { return "" }
        return (0..<4).map { cell in digits.digits(in: cell, at: time + 1).filter { $0.pose.opacity == 1 }.map { String($0.text) }.first ?? "_" }.joined()
    }

    private func focused(_ screen: Screen, _ field: Element) -> Int? {
        let rust = screen.rustCodeInput.flatMap { $0.element === field ? $0.field.frame : nil }
        guard let caret = rust ?? screen.painter.field.flatMap({ $0.element === field ? screen.caret($0.session, $0.edit.selection) : nil }) else { return nil }
        let origin = screen.absoluteFrame(field).origin
        return LoomCodeCells(count: 4, in: field.frame.size).index(at: CGPoint(x: caret.midX - origin.x, y: caret.midY - origin.y))
    }

    func testTabAndArrowsWalkTheCellsAndLeaveACompleteCodeByItsSubmit() throws {
        let (screen, field) = try open("12")
        XCTAssertTrue(screen.focus(on: "code"))
        XCTAssertEqual(focused(screen, field), 2)
        func after(_ key: String) -> Int? { press(key, in: screen); return focused(screen, field) }
        XCTAssertEqual(["tab", "tab", "tab", "shift+tab", "left", "right"].map(after), [3, 0, 1, 0, 3, 0])
        XCTAssertEqual(events, [])
        press("shift+tab", in: screen)
        try type("4", in: screen)
        XCTAssertEqual(focused(screen, field), 2)
        try type("3", in: screen)
        XCTAssertEqual(events, ["edit type 124", "edit type 1234"])
        XCTAssertEqual(after("tab"), 0)
        XCTAssertEqual(events.last, "submit 1234")
        press("ctrl+tab", in: screen)
        XCTAssertEqual(screen.painter.field?.element?.style.id, "name")
        press("shift+tab", in: screen)
        XCTAssertEqual(focused(screen, field), 3)
        XCTAssertEqual(screen.painter.field?.edit.selection.isEmpty, true)
    }

    func testBackspaceEmptiesItsCellAndStepsBackFromAnEmptyOne() throws {
        let (screen, field) = try open("1234")
        XCTAssertTrue(screen.focus(on: "code"))
        press("left", "backspace", in: screen)
        XCTAssertEqual(cells(screen, field), "12_4")
        XCTAssertEqual(focused(screen, field), 1)
        press("right", "backspace", in: screen)
        XCTAssertEqual(events, ["edit delete 124"])
        XCTAssertEqual(focused(screen, field), 1)
        screen.unfocus()
        XCTAssertEqual(cells(screen, field), "12_4")
        XCTAssertNil(focused(screen, field))
        XCTAssertTrue(screen.focus(on: "code"))
        XCTAssertEqual(focused(screen, field), 2)
        try type("7", in: screen)
        XCTAssertEqual(cells(screen, field), "1274")
        XCTAssertEqual(events, ["edit delete 124", "edit type 1274"])
        screen.runtime.set("code", .string("98"))
        XCTAssertEqual(cells(screen, field), "98__")
        XCTAssertEqual(focused(screen, field), 2)
    }

    func testOtherKeysShakeTheFocusedCell() throws {
        let (screen, field) = try open("1234")
        XCTAssertTrue(screen.focus(on: "code"))
        press("left", "delete", "home", "up", in: screen)
        XCTAssertEqual(beeps, 3)
        XCTAssertNotNil(screen.painter.shakes.offset(field, cell: 2, at: time))
        XCTAssertEqual(cells(screen, field), "1234")
        press("ctrl+a", "ctrl+x", "ctrl+z", "ctrl+backspace", in: screen)
        XCTAssertEqual(beeps, 3)
        XCTAssertEqual(focused(screen, field), 2)
        XCTAssertEqual(events, [])
        press("escape", in: screen)
        XCTAssertFalse(screen.editing)
    }

    func testAClickTakesTheCellUnderIt() throws {
        for rightToLeft in [false, true] {
            let (screen, field) = try open("1", outside: ".onTap { emit(\"around\") }", rightToLeft: rightToLeft)
            let places = LoomCodeCells(count: 4, in: field.frame.size)
            click(places.frame(3).midX, in: screen, field)
            XCTAssertEqual(focused(screen, field), 3)
            press("left", in: screen)
            XCTAssertEqual(focused(screen, field), 2)
            press("right", in: screen)
            try type("4", in: screen)
            XCTAssertEqual(cells(screen, field), "1__4")
            XCTAssertEqual(focused(screen, field), 1)
            XCTAssertEqual(events, ["edit type 14"])
            click(places.frame(1).maxX + 4, in: screen, field)
            XCTAssertNil(focused(screen, field))
            XCTAssertEqual(events, ["edit type 14", "around"])
        }
    }

    func testTheOtherMouseButtonsTakeTheCellUnderThem() throws {
        let paste = Screen.pasteSelection
        defer { Screen.pasteSelection = paste }
        let (screen, field) = try open("1"), places = LoomCodeCells(count: 4, in: field.frame.size)
        click(places.frame(2).midX, in: screen, field, button: 1)
        XCTAssertEqual(screen.openMenu?.enabled, [.paste])
        press("escape", in: screen)
        XCTAssertEqual(focused(screen, field), 2)
        var pastes = 0
        Screen.pasteSelection = { pastes += 1 }
        click(places.frame(3).midX, in: screen, field, button: 2)
        XCTAssertEqual(focused(screen, field), 3)
        XCTAssertEqual(pastes, 1)
    }

    func testALockedFieldKeepsTheKeyboardAndItsDigits() throws {
        let (screen, field) = try open("12")
        XCTAssertTrue(screen.focus(on: "code"))
        let session = UInt64(try XCTUnwrap(screen.painter.field).session)
        screen.runtime.set("locked", .bool(true))
        XCTAssertEqual(cells(screen, field), "12__")
        XCTAssertEqual(screen.accessNodes().filter { $0.element === field }.map(\.focused), [false, false, false, true, false])
        try type("3", in: screen)
        press("backspace", in: screen)
        screen.paste("1234")
        XCTAssertTrue(screen.imeSetComposingText("9", cursor: 1, session: session))
        XCTAssertTrue(screen.imeReplaceText(start: 0, end: 2, text: "9", cursor: 1, session: session))
        screen.openFocusedMenu()
        XCTAssertNil(screen.openMenu)
        XCTAssertEqual(cells(screen, field), "12__")
        XCTAssertEqual(events, [])
        screen.runtime.set("locked", .bool(false))
        XCTAssertEqual(cells(screen, field), "12__")
        try type("3", in: screen)
        XCTAssertEqual(events, ["edit type 123"])
        screen.runtime.set("locked", .bool(true))
        XCTAssertEqual(cells(screen, field), "123_")
        press("tab", in: screen)
        XCTAssertEqual(screen.painter.field?.element?.style.id, "name")
    }

    func testACompleteCodeIsSubmittedAfterItsFieldLostTheKeyboard() throws {
        let (screen, field) = try open("")
        screen.emitted = { [weak self, weak screen] name, args in
            self?.events.append(([name] + args.map(\.text)).joined(separator: " "))
            if name == "edit", args.last?.text == "1234" { screen?.unfocus() }
            return true
        }
        XCTAssertTrue(screen.focus(on: "code"))
        try type("123", in: screen)
        XCTAssertEqual(cells(screen, field), "123_")
        events = []
        try type("4", in: screen)
        XCTAssertEqual(events, ["edit type 1234", "submit 1234"])
        XCTAssertFalse(screen.editing)
        screen.runtime.set("code", .string("12"))
        XCTAssertEqual(cells(screen, field), "12__")
        XCTAssertTrue(screen.focus(on: "code"))
        let session = UInt64(try XCTUnwrap(screen.painter.field).session)
        XCTAssertTrue(screen.imeSetComposingText("34", cursor: 1, session: session))
        events = []
        screen.imeDismissed(session: session)
        XCTAssertEqual(events, ["edit type 1234", "submit 1234"])
        XCTAssertFalse(screen.editing)
    }

    func testAPasteTakesTheDigitsOfAMessage() throws {
        for text in ["12 34", "1 2 3 4\n", "验证码 1234，一分钟内有效", "⑩12-34"] {
            let (screen, field) = try open("9")
            XCTAssertTrue(screen.focus(on: "code"))
            screen.paste("123")
            screen.paste("12345")
            XCTAssertEqual(events, [])
            screen.paste(text)
            XCTAssertEqual(cells(screen, field), "1234")
            XCTAssertEqual(focused(screen, field), 3)
            XCTAssertEqual(events, ["edit paste 1234", "submit 1234"])
        }
    }

    func testTheSoftKeyboardFollowsTheCells() throws {
        let (screen, field) = try open("1234")
        XCTAssertTrue(screen.focus(on: "code"))
        let session = UInt64(try XCTUnwrap(screen.painter.field).session)
        click(LoomCodeCells(count: 4, in: field.frame.size).frame(1).midX, in: screen, field)
        XCTAssertTrue(screen.imeCommitText("٩", cursor: 1, session: session))
        XCTAssertTrue(screen.painter.shakes.isEmpty)
        XCTAssertTrue(screen.imePerformAction(101, session: session))
        XCTAssertTrue(screen.imePerformAction(107, session: session))
        XCTAssertTrue(screen.imeDeleteSurrounding(before: 1, after: 0, codePoints: false, session: session))
        XCTAssertEqual(cells(screen, field), "19_4")
        XCTAssertEqual(focused(screen, field), 1)
        XCTAssertTrue(screen.imePerformAction(108, session: session))
        XCTAssertEqual(focused(screen, field), 0)
        XCTAssertEqual(events, ["edit type 1934", "edit delete 194"])
        XCTAssertTrue(screen.imeCommitText("12341234", cursor: 1, session: session))
        XCTAssertEqual(cells(screen, field), "1234")
        XCTAssertEqual(events.filter { $0.hasPrefix("submit") }, ["submit 1234"])
        click(LoomCodeCells(count: 4, in: field.frame.size).frame(1).midX, in: screen, field)
        var syncs = 0
        screen.onFieldSync = { _, _ in syncs += 1 }
        events = []
        XCTAssertTrue(screen.imeBatch(begin: true, session: session))
        XCTAssertTrue(screen.imeCommitText("9", cursor: 1, session: session))
        XCTAssertTrue(screen.imeDeleteSurrounding(before: 1, after: 0, codePoints: false, session: session))
        XCTAssertEqual(syncs, 0)
        XCTAssertTrue(screen.imeBatch(begin: false, session: session))
        XCTAssertEqual(syncs, 1)
        XCTAssertEqual(cells(screen, field), "19_4")
        XCTAssertEqual(events, ["edit type 1934", "edit delete 194"])
    }

    func testAScreenReaderReadsAndTakesTheCells() throws {
        let (screen, field) = try open("7")
        let nodes = screen.accessNodes().filter { $0.element === field }
        XCTAssertEqual(nodes.map(\.role), [.group, .field, .field, .field, .field])
        guard nodes.count == 5 else { return }
        XCTAssertEqual(nodes.map(\.label), ["Login code", "Digit 1 of 4", "Digit 2 of 4", "Digit 3 of 4", "Digit 4 of 4"])
        XCTAssertEqual(nodes.map(\.value), ["7", "7", "", "", ""])
        XCTAssertEqual(nodes[2].frame.minX - nodes[1].frame.minX, 48)
        XCTAssertFalse(nodes.contains { $0.focused })
        screen.perform(nodes[3], .focus, value: .nan, text: "")
        XCTAssertEqual(focused(screen, field), 2)
        try type("5", in: screen)
        XCTAssertEqual(events, ["edit type 75"])
        let after = screen.accessNodes().filter { $0.element === field }
        XCTAssertEqual(after.map(\.value), ["75", "7", "", "5", ""])
        XCTAssertEqual(after.map(\.focused), [false, false, false, false, true])
        let secret = try super.open("VStack { CodeField(count: 4).secretField(\"code\") }")
        secret.setText("code", "1234")
        XCTAssertEqual(secret.accessNodes().map(\.value).filter { !$0.isEmpty }, ["1234", "1", "2", "3", "4"])
    }
}
