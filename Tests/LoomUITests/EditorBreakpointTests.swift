import AppKit
import XCTest
import LoomCore
import LoomUI
@testable import LoomTools

final class EditorBreakpointTests: XCTestCase {
    private func popup(in view: NSView) -> NSPopUpButton? {
        if let button = view as? NSPopUpButton, button.itemTitles.first == "No breakpoint" { return button }
        for child in view.subviews {
            if let button = popup(in: child) { return button }
        }
        return nil
    }

    func testRecompilingKeepsTheMenuAndBindsTheNewAction() throws {
        guard LoomDiagnostics.isAvailable else { return }
        _ = NSApplication.shared
        let compilers = (LoomCompilation.compile, LoomCompilation.compileWithModules)
        defer { (LoomCompilation.compile, LoomCompilation.compileWithModules) = compilers }
        LoomCompilation.useInProcessCompiler()
        let source = """
        state total = 0
        on prepare() { total = 1 }
        on confirm() { total = 2 }
        Text(total)
        """
        let editor = try LoomEditorView(editorConfiguration("Totals", source))
        let debugger = try XCTUnwrap(editor.journal.diagnostics.actionDebugger)
        let original = try XCTUnwrap(editor.preview?.runtime)
        let first = try XCTUnwrap(original.document.handlers.last?.action)
        debugger.breakpoints = [first]
        XCTAssertTrue(original.handle("confirm"))
        XCTAssertEqual(debugger.pausedAction, first)

        let button = try XCTUnwrap(popup(in: editor))
        button.selectItem(withTitle: "Break on confirm")
        XCTAssertTrue(button.sendAction(button.action, to: button.target))
        let item = try XCTUnwrap(button.selectedItem)
        func compile(_ text: String) throws -> LoomView {
            editor.codeView.string = text
            editor.codeView.rebuildLineIndex()
            editor.compile(immediately: true)
            XCTAssertEqual(editor.compilation?.source, text)
            return try XCTUnwrap(editor.preview)
        }
        let next = try compile("""
        state total = 0
        on prepare() { total = 1 }
        on confirm() { total = 42 }
        Text(total).onTap { total = 3 }
        """)
        let current = try XCTUnwrap(next.pageDocument.handlers.last?.action)
        XCTAssertNotEqual(current, first)
        XCTAssertNil(debugger.pausedAction)
        XCTAssertTrue(button.selectedItem === item)
        XCTAssertEqual(debugger.breakpoints, [current])
        XCTAssertTrue(next.runtime.handle("confirm"))
        XCTAssertEqual(debugger.pausedAction, current)
        debugger.continueExecution()
        XCTAssertEqual(next.runtime.value(of: "total"), .int(42))

        let moved = try compile("""
        state total = 0
        on confirm() { total = 3 }
        on cancel() { total = 4 }
        Text(total)
        """)
        XCTAssertEqual(button.itemTitles, ["No breakpoint", "Break on confirm", "Break on cancel"])
        XCTAssertEqual(button.indexOfSelectedItem, 1)
        XCTAssertEqual(debugger.breakpoints, [try XCTUnwrap(moved.pageDocument.handlers.first?.action)])
        let retained = try XCTUnwrap(button.selectedItem)
        _ = try compile("""
        state total = 0
        on confirm() { total = 3 }
        on clear() { total = 0 }
        Text(total)
        """)
        XCTAssertTrue(button.selectedItem === retained)
        XCTAssertEqual(button.itemTitles, ["No breakpoint", "Break on confirm", "Break on clear"])
        button.selectItem(at: 2)
        XCTAssertTrue(button.sendAction(button.action, to: button.target))
        XCTAssertFalse(debugger.breakpoints.isEmpty)
        _ = try compile("""
        state total = 0
        on confirm() { total = 3 }
        Text(total)
        """)
        XCTAssertEqual(button.indexOfSelectedItem, 0)
        XCTAssertTrue(debugger.breakpoints.isEmpty)
        _ = try compile("Text(0)")
        XCTAssertEqual(button.itemTitles, ["No breakpoint"])
        XCTAssertTrue(debugger.breakpoints.isEmpty)
    }
}
