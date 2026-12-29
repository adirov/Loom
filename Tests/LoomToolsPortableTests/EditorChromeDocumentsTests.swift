import LoomCompiler
import LoomCore
@testable import LoomTools
import XCTest

final class EditorChromeDocumentsTests: XCTestCase {
    func testEditorDocumentsCompileWithTheirInitialBindings() throws {
        let panels: [(String, String, Value)] = [
            (EditorChromeDocuments.consentGate, "detail", .string("")),
            (EditorChromeDocuments.previewBar, "themes", .list([.string("Day"), .string("Night")])),
            (EditorChromeDocuments.statusBar, "statusSummary", .string("Ready")),
            (EditorChromeDocuments.bottomHeader, "selected", .string("state")),
            (EditorChromeDocuments.diagnosticsList, "items", .list([])),
            (EditorChromeDocuments.testsList, "running", .bool(false)),
            (EditorChromeDocuments.tabsBar, "activeIndex", .int(-1)),
            (EditorChromeDocuments.paletteList, "selectedIndex", .int(0))
        ]
        for (source, key, initial) in panels {
            let document = try LoomCompiler.compile(source, trust: .app)
            let runtime = LoomRule(document: document, trust: .app)
            XCTAssertEqual(runtime.value(of: key), initial, key)
        }
    }

    func testToolbarStateEnablesInstallAndEmitsItsAction() throws {
        let document = try LoomCompiler.compile(EditorChromeDocuments.toolbar, trust: .app)
        let runtime = LoomTestPage(document: document, trust: .app)
        var events: [(String, [Value])] = []
        runtime.onEmit = { events.append(($0, $1)) }
        func installButton() -> Element? { runtime.element("tb.install") }

        var state = LoomEditorToolbarState()
        state.apply { key, initial in
            XCTAssertEqual(runtime.value(of: key), initial, key)
        }
        XCTAssertNil(installButton())

        state.install = .idle
        state.installTitle = "Apply"
        state.test = .passed
        state.testSummary = "3/3"
        state.apply(to: runtime.set)
        XCTAssertEqual(runtime.value(of: "installTitle"), .string("Apply"))
        XCTAssertEqual(runtime.value(of: "testBadge"), .string("3/3"))
        XCTAssertEqual(runtime.value(of: "testState"), .string("passed"))
        let button = try XCTUnwrap(installButton())
        runtime.perform(action: try XCTUnwrap(button.style.onTap), on: button)
        XCTAssertEqual(events.count, 1)
        XCTAssertEqual(events.first?.0, "action")
        XCTAssertEqual(events.first?.1, [.string("install")])
    }
}
