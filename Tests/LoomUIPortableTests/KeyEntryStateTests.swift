import LoomCompiler
import LoomCore
import XCTest
@testable import LoomUI

final class KeyEntryStateTests: XCTestCase {
    private func style(_ text: String, _ selection: [Int], _ modifiers: String = "") throws -> ElementStyle {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("KeyEntry(text: \"\(text)\", selection: \(selection))\(modifiers)"), trust: .app)
        var found: Element?
        func visit(_ e: Element) {
            if e.kind == .keyEntry { found = e }
            e.children.forEach(visit)
        }
        visit(runtime.root)
        return try XCTUnwrap(found).style
    }

    private func state(_ text: String, _ selection: [Int], locked: Bool = false) throws -> LoomKeyEntryState {
        var state = LoomKeyEntryState()
        _ = state.show(try style(text, selection, ".disabled(\(locked))"))
        return state
    }

    func testShowingANewStyleTellsWhatChanged() throws {
        var state = LoomKeyEntryState()
        XCTAssertNil(state.accessibilityLabel)
        XCTAssertNil(state.accessibilityValueDescription)
        XCTAssertEqual(state.show(try style("12.5", [1, 3], ".accessibility(label: \"Amount\", value: \"12.5 TON\")")), LoomKeyEntryState.Change(text: true, selection: true))
        XCTAssertEqual(state.accessibilityLabel, "Amount")
        XCTAssertEqual(state.accessibilityValueDescription, "12.5 TON")
        XCTAssertEqual(state.selectedRange, NSRange(location: 1, length: 2))
        XCTAssertFalse(state.locked)
        XCTAssertEqual(state.show(try style("12.5", [1, 3], ".disabled(true)")), LoomKeyEntryState.Change(text: false, selection: false))
        XCTAssertTrue(state.locked)
        XCTAssertNil(state.accessibilityLabel)
        XCTAssertEqual(state.show(try style("12.7", [1, 3])), LoomKeyEntryState.Change(text: true, selection: false))
        XCTAssertEqual(state.show(try style("12.7", [2, 2])), LoomKeyEntryState.Change(text: false, selection: true))
    }

    func testTabMovesFocusEvenWhenTheEntryTakesNoKeys() throws {
        for (locked, busy) in [(false, false), (true, false), (false, true)] {
            let state = try state("1", [1, 1], locked: locked)
            XCTAssertEqual(state.key(48, shift: false, busy: busy), .moveFocus(forward: true))
            XCTAssertEqual(state.key(48, shift: true, busy: busy), .moveFocus(forward: false))
            XCTAssertEqual(state.key(18, shift: false, busy: busy), locked || busy ? .ignored : .interpret)
        }
    }

    func testHomeAndEndAreCommandsAndArrowsAreInterpreted() throws {
        let state = try state("12", [1, 1])
        XCTAssertEqual(state.key(115, shift: false, busy: false), .send(LoomKeyEntry.command("home")))
        XCTAssertEqual(state.key(119, shift: true, busy: false), .send(LoomKeyEntry.command("end", shift: true)))
        for code: UInt16 in [36, 51, 53, 123, 124, 125, 126] { XCTAssertEqual(state.key(code, shift: false, busy: false), .interpret) }
        XCTAssertEqual(try self.state("12", [1, 1], locked: true).key(115, shift: false, busy: false), .ignored)
    }

    func testAnEmptyClipboardOrSelectionSendsNothing() throws {
        let state = try state("1234.5", [1, 3])
        XCTAssertEqual(state.insert("7", busy: false), LoomKeyEntry.text("insert", "7"))
        XCTAssertNil(state.insert("", busy: false))
        XCTAssertEqual(state.cut(busy: false), LoomKeyEntry.command("cut"))
        XCTAssertNil(try self.state("1234.5", [2, 2]).cut(busy: false))
        XCTAssertEqual(state.paste(busy: false) { "7,25" }, LoomKeyEntry.text("paste", "7,25"))
        XCTAssertNil(state.paste(busy: false) { nil })
        XCTAssertEqual(state.set("", busy: false), LoomKeyEntry.text("set", ""))
        XCTAssertEqual(state.select(NSRange(location: 1, length: 99), busy: false), LoomKeyEntry.select(1..<6))
        XCTAssertEqual(state.pointer("click", at: CGPoint(x: 3, y: 4), clicks: 2, shift: true, wasFocused: false, busy: false),
                       LoomKeyEntry.pointer("click", at: CGPoint(x: 3, y: 4), clicks: 2, shift: true, wasFocused: false))
    }

    func testALockedEntrySendsNoEditsAndNeverReadsTheClipboard() throws {
        let state = try state("1234.5", [1, 3], locked: true)
        var reads = 0
        func clipboard() -> String? {
            reads += 1
            return "7"
        }
        XCTAssertNil(state.insert("7", busy: false))
        XCTAssertNil(state.selectAll(busy: false))
        XCTAssertNil(state.cut(busy: false))
        XCTAssertNil(state.paste(busy: false, clipboard))
        XCTAssertNil(state.set("5", busy: false))
        XCTAssertNil(state.select(NSRange(location: 0, length: 1), busy: false))
        XCTAssertNil(state.pointer("drag", at: .zero, clicks: 1, shift: false, wasFocused: true, busy: false))
        XCTAssertEqual(state.action(for: "deleteBackward:", busy: false), .ignored)
        XCTAssertEqual(state.action(for: "selectAll:", busy: false), .ignored)
        XCTAssertEqual(state.action(for: "insertNewline:", busy: false), .ignored)
        XCTAssertFalse(state.validates("paste:", busy: false) { clipboard() != nil })
        XCTAssertEqual(reads, 0)
        XCTAssertTrue(state.validates("copy:", busy: false) { false })
        XCTAssertFalse(state.validates("cut:", busy: false) { true })
        XCTAssertFalse(state.validates("selectAll:", busy: false) { true })
    }

    func testABusyEntrySendsNoEditsUntilItIsReady() throws {
        let state = try state("1234.5", [1, 3])
        for (busy, count) in [(true, 0), (false, 8)] {
            let sent = [state.insert("7", busy: busy), state.selectAll(busy: busy), state.cut(busy: busy), state.paste(busy: busy) { "7" }, state.set("5", busy: busy),
                        state.select(NSRange(location: 0, length: 1), busy: busy), state.pointer("click", at: .zero, clicks: 1, shift: false, wasFocused: true, busy: busy),
                        state.pointer("drag", at: .zero, clicks: 1, shift: false, wasFocused: true, busy: busy)]
            XCTAssertEqual(sent.compactMap { $0 }.count, count)
            XCTAssertEqual(state.action(for: "deleteBackward:", busy: busy), busy ? .ignored : .send(LoomKeyEntry.command("deleteBackward")))
            for action in ["cut:", "paste:", "selectAll:"] { XCTAssertEqual(state.validates(action, busy: busy) { true }, !busy) }
            XCTAssertTrue(state.validates("copy:", busy: busy) { true })
        }
        XCTAssertEqual(state.action(for: "insertNewline:", busy: true), .ignored)
        XCTAssertEqual(state.action(for: "insertTab:", busy: true), .moveFocus(forward: true))
    }

    func testBindingsBecomeRecordsFocusMovesAndSubmits() throws {
        let state = try state("12", [1, 1])
        XCTAssertEqual(state.action(for: "insertNewline:", busy: false), .submit)
        XCTAssertEqual(state.action(for: "insertBacktab:", busy: false), .moveFocus(forward: false))
        XCTAssertEqual(state.action(for: "selectAll:", busy: false), .send(LoomKeyEntry.command("selectAll")))
        XCTAssertEqual(state.action(for: "moveWordRightAndModifySelection:", busy: false), .send(LoomKeyEntry.command("end", shift: true)))
        XCTAssertEqual(state.action(for: "cancelOperation:", busy: false), .pass)
        XCTAssertEqual(state.action(for: "noop:", busy: false), .ignored)
    }

    func testMenuItemsFollowTheSelectionTheTextAndTheClipboard() throws {
        let caret = try state("12", [1, 1]), empty = try state("", [0, 0]), marked = try state("12", [0, 1])
        for action in ["copy:", "cut:"] {
            XCTAssertFalse(caret.validates(action, busy: false) { true })
            XCTAssertTrue(marked.validates(action, busy: false) { false })
        }
        XCTAssertTrue(caret.validates("paste:", busy: false) { true })
        XCTAssertFalse(caret.validates("paste:", busy: false) { false })
        XCTAssertTrue(caret.validates("selectAll:", busy: false) { false })
        XCTAssertFalse(empty.validates("selectAll:", busy: false) { false })
        XCTAssertTrue(empty.validates("undo:", busy: false) { false })
        XCTAssertTrue(empty.validates(nil, busy: false) { false })
    }

    func testAccessibilityRangesCountUTF16AndStayInTheText() throws {
        let state = try state("1🇫🇷5", [1, 2])
        XCTAssertEqual(state.fullRange, NSRange(location: 0, length: 6))
        XCTAssertEqual(state.selectedRange, NSRange(location: 1, length: 4))
        XCTAssertEqual(state.string(in: NSRange(location: 5, length: 40)), "5")
        XCTAssertEqual(state.string(in: NSRange(location: 1, length: 4)), "🇫🇷")
        XCTAssertEqual(state.string(in: NSRange(location: 40, length: 2)), "")
    }
}
