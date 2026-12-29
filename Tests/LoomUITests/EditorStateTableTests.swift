import AppKit
import LoomCore
@testable import LoomTools
import LoomUI
import XCTest

final class EditorStateTableTests: XCTestCase {
    private func withState(_ source: String, _ check: (LoomEditorView, LoomView, NSTableView) throws -> Void) throws {
        let compilers = (LoomCompilation.compile, LoomCompilation.compileWithModules)
        defer { (LoomCompilation.compile, LoomCompilation.compileWithModules) = compilers }
        LoomCompilation.useInProcessCompiler()
        let config = try editorConfiguration("State", source)
        let rect = NSRect(x: 0, y: 0, width: 1200, height: 900)
        let window = NSWindow(contentRect: rect, styleMask: [.borderless], backing: .buffered, defer: false)
        let editor = LoomEditorView(config, frame: rect, backgroundCompilation: false)
        window.contentView = editor
        defer { window.contentView = nil }
        editor.layoutSubtreeIfNeeded()
        editor.compile(immediately: true)
        editor.selectBottomTab("state")
        editor.layoutSubtreeIfNeeded()
        func find(_ view: NSView) -> NSTableView? {
            if let table = view as? NSTableView, table.accessibilityIdentifier() == "editor.state" { return table }
            for child in view.subviews {
                if let table = find(child) { return table }
            }
            return nil
        }
        let table = try XCTUnwrap(find(editor))
        table.layoutSubtreeIfNeeded()
        try check(editor, XCTUnwrap(editor.preview), table)
    }

    private func field(_ table: NSTableView, _ row: Int) throws -> NSTextField {
        table.layoutSubtreeIfNeeded()
        return try XCTUnwrap(table.view(atColumn: 1, row: row, makeIfNecessary: false) as? NSTextField)
    }

    func testStateTableRefreshKeepsUnchangedValuesAndReplacesChangedControls() throws {
        try withState("""
        state page = 0
        state items = [1, 2]
        state enabled = true
        Text("Page \\(page)")
        """) { editor, preview, table in
            let items = try field(table, 1)
            XCTAssertEqual(items.stringValue, "[1, 2]")
            preview.runtime.set("page", .int(1))
            preview.updateNow()
            XCTAssertEqual(try field(table, 0).stringValue, "1")
            XCTAssertTrue(try field(table, 1) === items)
            preview.runtime.set("enabled", .string("draft"))
            preview.runtime.set("items", .list([.int(1), .int(3)]))
            preview.updateNow()
            XCTAssertEqual(try field(table, 1).stringValue, "[1, 3]")
            XCTAssertEqual(try field(table, 2).stringValue, "\"draft\"")
            editor.selectBottomTab("events")
            preview.runtime.set("page", .int(2))
            preview.updateNow()
            editor.selectBottomTab("state")
            editor.layoutSubtreeIfNeeded()
            XCTAssertEqual(try field(table, 0).stringValue, "2")
            XCTAssertTrue(editor.runCommand("preview.reset"))
            XCTAssertEqual(try field(table, 0).stringValue, "0")
            XCTAssertEqual(try field(table, 1).stringValue, "[1, 2]")
            let enabled = try XCTUnwrap(table.view(atColumn: 1, row: 2, makeIfNecessary: false) as? NSButton)
            XCTAssertEqual(enabled.state, .on)
            XCTAssertEqual(enabled.tag, 2)
        }
    }

    func testStateTableDefersPreviewUpdatesUntilItsTabIsSelected() throws {
        try withState("""
        state page = 0
        state flag = true
        Text(str(page))
        """) { editor, preview, table in
            let previous = try field(table, 0)
            editor.selectBottomTab("events")
            for page in 1...3 {
                preview.runtime.set("page", .int(page))
                preview.runtime.set("flag", .string("draft"))
                preview.updateNow()
                XCTAssertTrue(table.view(atColumn: 1, row: 0, makeIfNecessary: false) === previous)
            }
            preview.runtime.set("page", .int(4))
            editor.selectBottomTab("state")
            XCTAssertEqual(try field(table, 0).stringValue, "4")
            XCTAssertEqual(try field(table, 1).stringValue, "\"draft\"")
        }
    }

    func testOffscreenStateRowChangesControlBeforeScrollingBack() throws {
        let middle = (0..<25).map { "state counter\($0) = \($0)" }.joined(separator: "\n")
        try withState("""
        state page = 0
        \(middle)
        state status = true
        Text("Page \\(page)")
        """) { _, preview, table in
            let last = table.numberOfRows - 1
            XCTAssertFalse(table.rows(in: table.visibleRect).contains(last))
            preview.runtime.set("status", .string("done"))
            preview.runtime.set("page", .int(1))
            preview.updateNow()
            XCTAssertEqual(try field(table, 0).stringValue, "1")
            table.scrollRowToVisible(last)
            let status = try field(table, last)
            XCTAssertEqual(status.stringValue, "\"done\"")
            XCTAssertEqual(status.tag, last)
        }
    }

    func testCoalescedUpdatesPreserveLiteralSpelling() throws {
        try withState("""
        state page = 0
        state items = []
        state offset = 0
        Text("Page \\(page)")
        """) { _, preview, table in
            preview.runtime.set("items", .list([.string("é")]))
            preview.runtime.set("offset", .double(0))
            preview.updateNow()
            XCTAssertEqual(try field(table, 1).stringValue, "[\"é\"]")
            preview.runtime.set("items", .list([]))
            preview.runtime.set("items", .list([.string("e\u{301}")]))
            preview.runtime.set("offset", .int(1))
            preview.runtime.set("offset", .double(-0.0))
            preview.runtime.set("page", .int(1))
            preview.updateNow()
            XCTAssertEqual(try field(table, 0).stringValue, "1")
            XCTAssertEqual(Array(try field(table, 1).stringValue.utf8), Array("[\"e\u{301}\"]".utf8))
            XCTAssertEqual(try field(table, 2).stringValue, "-0.0")
        }
    }

    func testStateTableMasksAfterRecompilingAndChangingAnotherSlot() throws {
        let source = """
        state locked = false
        state sample = "example"
        TextField("Value", text: $sample)
        """
        try withState(source) { editor, _, table in
            XCTAssertTrue(try field(table, 1).isEditable)
            editor.codeView.string = source + ".secure(locked)"
            editor.compile(immediately: true)
            XCTAssertNil(editor.errorText)
            let preview = try XCTUnwrap(editor.preview)
            for flag in [false, true, false] {
                preview.runtime.set("locked", .bool(flag))
                preview.updateNow()
                let masked = try field(table, 1)
                XCTAssertFalse(masked.isEditable)
                XCTAssertEqual(masked.stringValue, "\"<redacted>\"")
            }
            editor.codeView.string = source
            editor.compile(immediately: true)
            XCTAssertTrue(try field(table, 1).isEditable)
            XCTAssertEqual(try field(table, 1).stringValue, "\"example\"")
        }
    }

    func testStateUpdatesDuringEditingRefreshAfterEditingEnds() throws {
        try withState("""
        state page = 0
        state label = "title"
        state step = 0
        Text("Page \\(page) step \\(step)")
        """) { _, preview, table in
            let label = try field(table, 1)
            label.selectText(nil)
            let editing = try XCTUnwrap(label.currentEditor())
            editing.string = "\"draft\""
            preview.runtime.set("page", .int(1))
            preview.updateNow()
            table.layoutSubtreeIfNeeded()
            XCTAssertTrue(label.currentEditor() === editing)
            XCTAssertEqual(editing.string, "\"draft\"")
            XCTAssertTrue(label.abortEditing())
            preview.runtime.set("step", .int(2))
            preview.updateNow()
            XCTAssertEqual(try field(table, 0).stringValue, "1")
            XCTAssertEqual(try field(table, 1).stringValue, "\"title\"")
            XCTAssertEqual(try field(table, 2).stringValue, "2")
        }
    }
}
