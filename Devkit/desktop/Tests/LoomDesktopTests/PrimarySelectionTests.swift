@testable import LoomRenderer
import XCTest

final class PrimarySelectionTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 300, height: 120) }
    private var offered: [String] = []
    private var copied: [String] = []
    private var pastes = 0

    override func setUp() {
        super.setUp()
        hold(Screen.offerSelection, { [unowned self] in offered.append($0) }) { Screen.offerSelection = $0 }
        hold(Screen.pasteSelection, { [unowned self] in pastes += 1 }) { Screen.pasteSelection = $0 }
        hold(Screen.copy, { [unowned self] in copied.append($0); return true }) { Screen.copy = $0 }
    }

    private func open(_ body: String = "Text(shown).selectable().frame(width: 300, height: 40, alignment: .leading).id(\"text\")") throws -> Screen {
        try super.open("state shown = \"alpha beta\"\nZStack(alignment: .topLeading) { \(body) }")
    }

    private func press(_ screen: Screen, _ p: CGPoint, to end: CGPoint? = nil, button: UInt32 = 0, clicks: Int = 1, modifiers: UInt32 = 0) {
        screen.down(p, button: button, clicks: clicks, modifiers: modifiers)
        if let end { screen.move(end, held: true) }
        screen.up(end ?? p, button: button, clicks: clicks, modifiers: modifiers)
        screen.frame(size, scale: 1, time: 0)
    }

    private let field = "TextField(\"Name\", text: $shown).id(\"name\").frame(width: 300, height: 40).onChange { emit(\"name\", shown) }"
    private let left = CGPoint(x: 3, y: 20), right = CGPoint(x: 290, y: 20)

    func testAMouseSelectionInAFieldIsOffered() throws {
        let screen = try open(field)
        press(screen, right)
        XCTAssertEqual(offered, [])
        press(screen, left, to: right)
        press(screen, left, clicks: 2)
        press(screen, left, clicks: 3)
        XCTAssertEqual(offered, ["alpha beta", "alpha", "alpha beta"])
        press(screen, left)
        screen.key("a", modifiers: 0)
        XCTAssertEqual(offered.dropFirst(3), ["alpha beta"])
        XCTAssertEqual(copied, [])
    }

    func testAKeyboardSelectionInAFieldIsOffered() throws {
        let screen = try open(field)
        press(screen, right)
        XCTAssertEqual(offered, [])
        screen.key("home", modifiers: 1)
        XCTAssertEqual(offered, ["alpha beta"])
        screen.key("left", modifiers: 0)
        screen.key("c", modifiers: 16)
        XCTAssertEqual(offered, ["alpha beta"])
        screen.key("a", modifiers: 16)
        XCTAssertEqual(offered, ["alpha beta", "alpha beta"])
        screen.key("right", modifiers: 0)
        screen.key("left", modifiers: 1)
        XCTAssertEqual(offered.last, "a")
        let plain = try open(#"TextField("Name", text: $shown).frame(width: 300, height: 40)"#)
        press(plain, left, clicks: 2)
        plain.paste("😎")
        plain.key("left", modifiers: 1)
        XCTAssertEqual(offered, ["alpha beta", "alpha beta", "a", "alpha", "😎"])
        XCTAssertEqual(copied, [])
    }

    func testAFieldThatTakesTheFocusByTabOffersNothing() throws {
        let screen = try open("VStack(spacing: 0) { \(field); TextField(\"Other\", text: $shown).id(\"other\").frame(width: 300, height: 40) }")
        press(screen, right)
        screen.key("tab", modifiers: 0)
        screen.key("tab", modifiers: 1)
        XCTAssertEqual(offered, [])
        screen.key("right", modifiers: 0)
        screen.key("home", modifiers: 1)
        XCTAssertEqual(offered, ["alpha beta"])
    }

    func testAMouseSelectionInTextIsOffered() throws {
        let screen = try open()
        let end = try XCTUnwrap(screen.type.placed(element(screen, "text")).rects(0..<10).first).maxX
        press(screen, CGPoint(x: 3, y: 20))
        XCTAssertEqual(offered, [])
        press(screen, CGPoint(x: 3, y: 20), clicks: 2)
        press(screen, CGPoint(x: 1, y: 20), to: right)
        XCTAssertEqual(offered, ["alpha", "alpha beta"])
        press(screen, CGPoint(x: 3, y: 20), clicks: 2)
        press(screen, CGPoint(x: end - 1, y: 20), modifiers: 1)
        XCTAssertEqual(offered.last, "alpha beta")
        XCTAssertEqual(offered.count, 4)
        XCTAssertEqual(copied, [])
    }

    func testDraggingBackToThePressOffersOnlyWhatIsStillSelected() throws {
        let screen = try open()
        let first = try XCTUnwrap(screen.type.placed(element(screen, "text")).rects(0..<1).first)
        let start = CGPoint(x: first.midX - 0.75, y: first.midY), near = CGPoint(x: first.midX + 0.75, y: first.midY)
        for clicks in 1...2 {
            screen.down(start, button: 0, clicks: clicks, modifiers: 0)
            screen.move(near, held: true)
            XCTAssertEqual(screen.selectedText, clicks == 1 ? nil : "alpha")
            screen.move(right, held: true)
            XCTAssertEqual(screen.selectedText, "alpha beta")
            screen.move(near, held: true)
            XCTAssertEqual(screen.selectedText, clicks == 1 ? "a" : "alpha")
            screen.move(start, held: true)
            screen.up(start, button: 0, clicks: clicks, modifiers: 0)
            XCTAssertEqual(screen.selectedText, clicks == 1 ? nil : "alpha")
        }
        XCTAssertEqual(offered, ["alpha"])
    }

    func testSecretTextIsNeverOffered() throws {
        for body in [
            "TextField(\"Password\", text: $shown).secure().frame(width: 300, height: 40)",
            "TextField(\"Password\").secretField(\"password\").frame(width: 300, height: 40)",
            "KeyEntry(text: shown, selection: [0, 5]).frame(width: 300, height: 40).onChange { emit(\"edit\", newValue) }",
        ] {
            let screen = try open(body)
            press(screen, left)
            screen.type("hidden")
            for clicks in 1...3 { press(screen, left, to: right, clicks: clicks) }
            press(screen, left, clicks: 2)
            press(screen, right)
            screen.key("home", modifiers: 1)
            screen.key("a", modifiers: 16)
        }
        XCTAssertEqual(offered, [])
    }

    func testAMiddleClickPastesAtThePointer() throws {
        let screen = try open(field)
        var session: UInt32?
        screen.onFieldSync = { field, _ in session = field?.session }
        press(screen, left, button: 2)
        XCTAssertEqual(pastes, 1)
        XCTAssertTrue(screen.editing)
        screen.edit(4, session: try XCTUnwrap(session), range: nil, text: "new ", selected: nil)
        XCTAssertEqual(events, ["name new alpha beta"])
        press(screen, left, clicks: 3)
        press(screen, right, button: 2)
        screen.edit(4, session: try XCTUnwrap(session), range: nil, text: "!", selected: nil)
        XCTAssertEqual(events.last, "name new alpha beta!")
        XCTAssertEqual(offered, ["new alpha beta"])
        let plain = try open(#"TextField("Name", text: $shown).frame(width: 300, height: 40)"#)
        plain.onFieldSync = screen.onFieldSync
        press(plain, right)
        plain.click(right, button: 2)
        plain.edit(4, session: try XCTUnwrap(session), range: nil, text: "!", selected: nil)
        XCTAssertEqual(plain.runtime.value(of: "shown")?.text, "alpha beta!")
    }

    func testAMiddleClickNeedsAFieldThatTakesText() throws {
        for body in [field + ".disabled(true)", field + ".busy(true)", field + ".takesFocus(false)", "Rect().frame(width: 300, height: 40).onTap { emit(\"tap\") }", "Text(shown).selectable()"] {
            let screen = try open(body)
            press(screen, left, button: 2)
            XCTAssertFalse(screen.editing)
        }
        XCTAssertEqual(pastes, 0)
        XCTAssertEqual(events, [])
        Screen.pasteSelection = nil
        Screen.offerSelection = nil
        let screen = try open(field)
        press(screen, left, button: 2)
        XCTAssertFalse(screen.editing)
        press(screen, left, clicks: 2)
        XCTAssertEqual(offered, [])
    }

    func testTheClearButtonOfASearchFieldOffersNothing() throws {
        let screen = try open("SearchField(\"Search\", text: $shown).frame(width: 300, height: 40).onChange { emit(\"search\", shown) }")
        press(screen, CGPoint(x: 60, y: 20), clicks: 3)
        XCTAssertEqual(offered, ["alpha beta"])
        press(screen, CGPoint(x: 286, y: 20))
        XCTAssertEqual(events, ["search "])
        XCTAssertEqual(offered, ["alpha beta"])
    }
}
