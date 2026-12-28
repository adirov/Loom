import CLoomHost
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class TextDragTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 300, height: 400) }
    override var holdsClock: Bool { true }
    private let control: UInt32 = 18

    private func open(_ body: String, note: String = "one two three") throws -> Screen {
        try super.open("""
        state note = "\(note)"
        state other = "abc def"
        VStack { \(body) }
        """, held: true)
    }

    private func note(_ options: String = "", text: String = "one two three", selecting range: Range<Int> = 0..<4) throws -> (Screen, Field) {
        let screen = try open("TextField(\"Note\", text: $note)\(options).id(\"note\").fillWidth()", note: text)
        XCTAssertTrue(screen.focus(on: "note"))
        let field = try XCTUnwrap(screen.painter.field)
        field.edit.select(range)
        screen.frame(size, scale: 1, time: 0)
        return (screen, field)
    }

    private func text(_ screen: Screen, _ id: String) throws -> String {
        screen.frame(size, scale: 1, time: 0)
        return screen.painter.texts.text(try element(screen, id))
    }

    private func place(_ screen: Screen, _ id: String, _ offset: Int, by shift: CGFloat = 0) throws -> CGPoint {
        let e = try element(screen, id), field = screen.painter.field.flatMap { $0.element === e ? $0 : nil }
        let caret = FieldLayout(e, screen.type, field: field, texts: screen.painter.texts).caret(offset)
        return screen.window(e).apply(CGPoint(x: caret.minX + shift, y: caret.midY))
    }

    private func lift(_ screen: Screen, _ start: CGPoint, to end: CGPoint, modifiers: UInt32 = 0) {
        screen.down(start, button: 0, clicks: 1, modifiers: 0)
        screen.move(end, held: true, modifiers: modifiers)
    }

    private func drag(_ screen: Screen, _ start: CGPoint, to end: CGPoint, modifiers: UInt32 = 0) {
        lift(screen, start, to: end, modifiers: modifiers)
        screen.frame(size, scale: 1, time: 0)
        screen.up(end, button: 0, clicks: 1, modifiers: modifiers)
        screen.frame(size, scale: 1, time: 0)
    }

    func testSelectedTextMovesWithinItsFieldAsOneUndoStep() throws {
        for options in ["", ".lineLimit(4)"] {
            let (screen, field) = try note(options)
            let start = try place(screen, "note", 1), end = try place(screen, "note", 8)
            lift(screen, start, to: end)
            screen.frame(size, scale: 1, time: 0)
            XCTAssertEqual(field.edit.selection, 0..<4, options)
            XCTAssertEqual(field.edit.text, "one two three", options)
            XCTAssertEqual(screen.painter.textDrag?.target?.spot.offset, 8, options)
            XCTAssertEqual(screen.painter.textDrag?.cursor, UInt32(LOOM_CURSOR_ARROW), options)
            XCTAssertEqual(screen.tooltip?.text, "one ", options)
            screen.up(end, button: 0, clicks: 1, modifiers: 0)
            screen.frame(size, scale: 1, time: 0)
            XCTAssertNil(screen.painter.textDrag, options)
            XCTAssertNil(screen.tooltip, options)
            XCTAssertEqual(try text(screen, "note"), "two one three", options)
            XCTAssertEqual(field.edit.selected, "one ", options)
            XCTAssertEqual(field.edit.undoDepth, 1, options)
            screen.key("z", modifiers: control)
            XCTAssertEqual(try text(screen, "note"), "one two three", options)
            XCTAssertEqual(field.edit.selection, 0..<4, options)
        }
    }

    func testHeldTextLightsUpNoButtonThatMovesUnderIt() throws {
        let screen = try open("TextField(\"Note\", text: $note).id(\"note\"); if other != \"\" { Rect().frame(width: 300, height: 90) }; Rect().frame(width: 300, height: 250).hoverColor(.red).onTap {}")
        XCTAssertTrue(screen.focus(on: "note"))
        try XCTUnwrap(screen.painter.field).edit.select(0..<4)
        screen.frame(size, scale: 1, time: 0)
        let end = CGPoint(x: 150, y: 110)
        lift(screen, try place(screen, "note", 1), to: end)
        screen.runtime.set("other", .string(""))
        for step in 1...3 { screen.frame(size, scale: 1, time: Double(step)) }
        XCTAssertNil(screen.highlighted)
        screen.up(end, button: 0, clicks: 1, modifiers: 0)
        XCTAssertNotNil(screen.highlighted)
    }

    func testControlCopiesTheText() throws {
        let (screen, field) = try note()
        let end = try place(screen, "note", 8)
        lift(screen, try place(screen, "note", 1), to: end, modifiers: control)
        XCTAssertEqual(screen.painter.textDrag?.cursor, UInt32(LOOM_CURSOR_DRAG_COPY))
        screen.move(end, held: true)
        XCTAssertEqual(screen.painter.textDrag?.cursor, UInt32(LOOM_CURSOR_ARROW))
        screen.up(end, button: 0, clicks: 1, modifiers: control)
        XCTAssertEqual(try text(screen, "note"), "one two one three")
        XCTAssertEqual(field.edit.selection, 8..<12)
    }

    func testAClickInsideTheSelectionStillSetsTheCaret() throws {
        let (screen, field) = try note(selecting: 0..<7)
        let start = try place(screen, "note", 5)
        lift(screen, start, to: CGPoint(x: start.x + 2, y: start.y))
        XCTAssertEqual(field.edit.selection, 0..<7)
        screen.up(CGPoint(x: start.x + 2, y: start.y), button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(field.edit.selection, 5..<5)
        XCTAssertEqual(field.edit.text, "one two three")
        field.edit.select(0..<7)
        screen.down(start, button: 0, clicks: 2, modifiers: 0)
        XCTAssertEqual(field.edit.selected, "two")
        screen.up(start, button: 0, clicks: 2, modifiers: 0)
        field.edit.select(0..<3)
        screen.down(start, button: 0, clicks: 1, modifiers: 1)
        XCTAssertEqual(field.edit.selection, 0..<5)
        XCTAssertNil(screen.painter.textDrag)
    }

    func testADragOutsideTheSelectionStillSelects() throws {
        let (screen, field) = try note()
        drag(screen, try place(screen, "note", 5), to: try place(screen, "note", 9))
        XCTAssertEqual(field.edit.selection, 5..<9)
        XCTAssertEqual(field.edit.text, "one two three")
    }

    func testADropOnTheTextItselfOrOutsideOfAFieldChangesNothing() throws {
        let (screen, field) = try note(selecting: 0..<7)
        let start = try place(screen, "note", 1)
        for (end, cursor) in [(try place(screen, "note", 5), LOOM_CURSOR_ARROW), (CGPoint(x: 150, y: 390), LOOM_CURSOR_NOT_ALLOWED)] {
            lift(screen, start, to: end)
            XCTAssertEqual(screen.painter.textDrag?.cursor, UInt32(cursor))
            XCTAssertNil(screen.painter.textDrag?.target)
            screen.up(end, button: 0, clicks: 1, modifiers: 0)
            XCTAssertEqual(field.edit.text, "one two three")
            XCTAssertEqual(field.edit.selection, 0..<7)
            XCTAssertEqual(field.edit.undoDepth, 0)
        }
    }

    func testADropAtTheEdgeOfTheTextItselfLeavesNoUndoStep() throws {
        for (edge, shift) in [(4, CGFloat(-1)), (8, CGFloat(1))] {
            let (screen, field) = try note(selecting: 4..<8)
            screen.type("x")
            screen.key("z", modifiers: control)
            XCTAssertEqual(try text(screen, "note"), "one two three")
            XCTAssertEqual(field.edit.selection, 4..<8)
            let start = try place(screen, "note", 6), end = try place(screen, "note", edge, by: shift)
            lift(screen, start, to: end)
            XCTAssertEqual(screen.painter.textDrag?.target?.spot.offset, edge)
            screen.up(end, button: 0, clicks: 1, modifiers: 0)
            XCTAssertEqual(try text(screen, "note"), "one two three")
            XCTAssertEqual(field.edit.selection, 4..<8)
            XCTAssertEqual(field.edit.undoDepth, 0)
            screen.key("z", modifiers: control | 1)
            XCTAssertEqual(try text(screen, "note"), "one xthree")
        }
    }

    func testEscapeAndAChangeByTheProgramCancelTheDrag() throws {
        let (screen, field) = try note()
        let start = try place(screen, "note", 1), end = try place(screen, "note", 8)
        lift(screen, start, to: end)
        XCTAssertTrue(screen.takes("escape", modifiers: 0))
        XCTAssertNil(screen.painter.textDrag)
        screen.move(start, held: true)
        screen.up(end, button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(field.edit.text, "one two three")
        XCTAssertEqual(field.edit.selection, 0..<4)
        XCTAssertTrue(screen.painter.field === field)
        lift(screen, start, to: end)
        screen.change(0) { $0.set("note", .string("four five six")) }
        screen.frame(size, scale: 1, time: 0)
        XCTAssertNil(screen.painter.textDrag)
        screen.up(end, button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(try text(screen, "note"), "four five six")
    }

    func testTheHostGetsTheTextOfADragUntilItEnds() throws {
        let kept = RenderWindows.current, window = TestRenderWindow()
        defer { RenderWindows.current = kept }
        RenderWindows.current = window
        let (screen, field) = try note()
        let start = try place(screen, "note", 1), end = try place(screen, "note", 8)
        lift(screen, start, to: CGPoint(x: start.x + 1, y: start.y))
        XCTAssertEqual(window.offers, [])
        screen.move(end, held: true)
        screen.move(CGPoint(x: -1, y: -1), held: true)
        XCTAssertEqual(window.offers, ["one "])
        screen.settlePress()
        XCTAssertEqual(window.offers, ["one ", ""])
        XCTAssertEqual(field.edit.text, "one two three")
        XCTAssertEqual(field.edit.selection, 0..<4)
        drag(screen, start, to: end)
        XCTAssertEqual(window.offers, ["one ", "", "one ", ""])
        let (secret, _) = try note(".secure()")
        drag(secret, try place(secret, "note", 1), to: try place(secret, "note", 8))
        XCTAssertEqual(window.offers.count, 4)
    }

    func testAnotherFieldGetsACopyAndTheFocus() throws {
        let screen = try open("""
        TextField("Note", text: $note).id("note").fillWidth()
        TextField("Other", text: $other).lineLimit(3).id("other").fillWidth()
        """)
        XCTAssertTrue(screen.focus(on: "note"))
        try XCTUnwrap(screen.painter.field).edit.select(4..<8)
        screen.frame(size, scale: 1, time: 0)
        drag(screen, try place(screen, "note", 5), to: try place(screen, "other", 4))
        XCTAssertEqual(try text(screen, "note"), "one two three")
        XCTAssertEqual(try text(screen, "other"), "abc two def")
        let field = try XCTUnwrap(screen.painter.field)
        XCTAssertTrue(try field.element === element(screen, "other"))
        XCTAssertEqual(field.edit.selected, "two ")
        screen.key("z", modifiers: control)
        XCTAssertEqual(try text(screen, "other"), "abc def")
    }

    func testADropIntoAFieldWithLittleRoomTakesWhatFits() throws {
        let screen = try open("""
        TextField("Note", text: $note).id("note").fillWidth()
        TextField("Other", text: $other).limit(9).id("other").fillWidth()
        """)
        XCTAssertTrue(screen.focus(on: "note"))
        try XCTUnwrap(screen.painter.field).edit.select(4..<8)
        screen.frame(size, scale: 1, time: 0)
        drag(screen, try place(screen, "note", 5), to: try place(screen, "other", 4))
        XCTAssertEqual(try text(screen, "note"), "one two three")
        XCTAssertEqual(try text(screen, "other"), "abc twdef")
        XCTAssertEqual(try XCTUnwrap(screen.painter.field).edit.selected, "tw")
    }

    func testSecureAndDisabledFieldsNeitherGiveNorTake() throws {
        for options in [".secure()", ".disabled(true)", ".limit(7)", ".allow(\"[a-c]\")"] {
            let screen = try open("""
            TextField("Note", text: $note).id("note").fillWidth()
            TextField("Other", text: $other)\(options).id("other").fillWidth()
            """)
            XCTAssertTrue(screen.focus(on: "note"))
            let field = try XCTUnwrap(screen.painter.field)
            field.edit.select(4..<8)
            screen.frame(size, scale: 1, time: 0)
            drag(screen, try place(screen, "note", 5), to: try place(screen, "other", 4))
            XCTAssertEqual(try text(screen, "other"), "abc def", options)
            XCTAssertTrue(screen.painter.field === field, options)
            XCTAssertEqual(field.edit.selection, 4..<8, options)
        }
        let (screen, field) = try note(".secure()")
        drag(screen, try place(screen, "note", 1), to: try place(screen, "note", 8))
        XCTAssertEqual(field.edit.selection, 1..<8)
        XCTAssertEqual(field.edit.text, "one two three")
    }

    func testTheCaretOfADropStaysBetweenLettersInBothDirections() throws {
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}", text = "ab \(family) שלום עולם end"
        let whole = text.reduce(into: (at: 0, seen: Set([0]))) { $0.at += $1.utf16.count; $0.seen.insert($0.at) }.seen
        for options in ["", ".lineLimit(4)"] {
            let (screen, field) = try note(options, text: text, selecting: 0..<2)
            let e = try element(screen, "note"), rect = screen.window(e).bounds(CGRect(origin: .zero, size: e.frame.size)), start = try place(screen, "note", 1)
            var seen: Set<Int> = []
            screen.down(start, button: 0, clicks: 1, modifiers: 0)
            for x in stride(from: rect.minX + 1, to: rect.maxX, by: 2) {
                screen.move(CGPoint(x: x, y: start.y), held: true)
                if let offset = screen.painter.textDrag?.target?.spot.offset { seen.insert(offset) }
            }
            XCTAssertTrue(seen.isSubset(of: whole), "\(seen.subtracting(whole))")
            XCTAssertGreaterThan(seen.count, 12)
            let end = CGPoint(x: rect.maxX - 1, y: start.y)
            screen.move(end, held: true)
            screen.up(end, button: 0, clicks: 1, modifiers: 0)
            XCTAssertEqual(field.edit.text, " \(family) שלום עולם endab")
        }
    }

    func testAFieldScrollsWhileTheTextIsHeldAtItsEdge() throws {
        let lines = (1...40).map(String.init).joined(separator: "\\n")
        for (text, options) in [(lines, ".lineLimit(4)"), (String(repeating: "long line ", count: 40), "")] {
            for focused in [true, false] {
                let screen = try open("""
                TextField("Other", text: $other).id("other").fillWidth()
                TextField("Note", text: $note)\(options).id("note").fillWidth()
                """, note: text)
                XCTAssertTrue(screen.focus(on: focused ? "note" : "other"))
                let source = try XCTUnwrap(screen.painter.field)
                source.edit.select(0..<2)
                source.scroll = 0
                source.shift = 0
                screen.frame(size, scale: 1, time: 0)
                source.scroll = 0
                source.shift = 0
                let e = try element(screen, "note"), rect = screen.window(e).bounds(CGRect(origin: .zero, size: e.frame.size))
                let start = try place(screen, focused ? "note" : "other", 0, by: 2)
                func offset() -> Int? { screen.painter.textDrag?.target?.spot.offset }
                lift(screen, start, to: options.isEmpty ? CGPoint(x: rect.maxX - 13, y: rect.midY) : CGPoint(x: rect.minX + 40, y: rect.maxY - 3))
                var last = try XCTUnwrap(offset())
                for step in 1...20 { screen.frame(size, scale: 1, time: Double(step) * 0.06) }
                XCTAssertGreaterThan(try XCTUnwrap(offset()), last + 8, "\(options) \(focused)")
                screen.move(CGPoint(x: rect.midX, y: rect.midY), held: true)
                last = try XCTUnwrap(offset())
                screen.frame(size, scale: 1, time: 2)
                XCTAssertEqual(offset(), last, "\(options) \(focused)")
                screen.up(CGPoint(x: rect.midX, y: rect.midY), button: 0, clicks: 1, modifiers: 0)
                XCTAssertEqual(screen.painter.field?.edit.selection.count, 2)
                XCTAssertEqual(screen.painter.field?.edit.selection.lowerBound, focused ? last - 2 : last, "\(options) \(focused)")
            }
        }
    }

    func testExternalTextShowsDropCaretAndDropsIntoFieldsAsOneUndoStep() throws {
        for (body, dropped, expected, selected) in [
            ("TextField(\"Note\", text: $note).id(\"note\").fillWidth()", "big ", "one big two three", "big "),
            ("TextField(\"Note\", text: $note).lineLimit(4).id(\"note\").fillWidth()", "a\nb ", "one a\nb two three", "a\nb "),
            ("SearchField(\"Find\", text: $note).id(\"note\").fillWidth()", "a\nb ", "one a b two three", "a b "),
            ("TokenField(\"To\", text: $note, tokens: []).id(\"note\").fillWidth()", "big ", "one big two three", "big "),
        ] {
            let screen = try open(body)
            let spot = try place(screen, "note", 4)
            screen.carry(DraggedContent(text: ""))
            screen.dragFiles(to: spot)
            XCTAssertEqual(screen.painter.fieldDrop?.spot.offset, 4, body)
            screen.dragFiles(to: nil)
            XCTAssertNil(screen.painter.fieldDrop, body)
            screen.carry(DraggedContent(text: dropped))
            XCTAssertTrue(screen.dropFiles(at: spot), body)
            XCTAssertNil(screen.painter.fieldDrop, body)
            XCTAssertEqual(try text(screen, "note"), expected, body)
            let field = try XCTUnwrap(screen.painter.field)
            XCTAssertEqual(field.edit.selected, selected, body)
            XCTAssertEqual(field.edit.undoDepth, 1, body)
            screen.key("z", modifiers: control)
            XCTAssertEqual(try text(screen, "note"), "one two three", body)
        }
        for options in [".secure()", ".disabled(true)", ".limit(7)", ".allow(\"[a-c]\")"] {
            let screen = try open("TextField(\"Other\", text: $other)\(options).id(\"other\").fillWidth()")
            let spot = try place(screen, "other", 4)
            screen.carry(DraggedContent(text: "xyz"))
            XCTAssertFalse(screen.dropFiles(at: spot), options)
            XCTAssertEqual(try text(screen, "other"), "abc def", options)
        }
    }
}
