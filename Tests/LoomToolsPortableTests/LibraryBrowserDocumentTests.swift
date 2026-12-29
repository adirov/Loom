import LoomCompiler
import LoomCore
@testable import LoomTools
import XCTest

final class LibraryBrowserDocumentTests: XCTestCase {
    private var model = LibraryBrowserState()
    private var runtime: LoomTestPage!
    private var outcome = LibraryBrowserState.Outcome.none

    override func setUpWithError() throws {
        model.source = "state probeLeft = 1\nstate probeRight = 2\nText(probeLeft)"
        runtime = LoomTestPage(document: try LoomCompiler.compile(EditorChromeDocuments.libraryBrowser, trust: .app), trust: .app)
        runtime.onEmit = { [unowned self] name, args in outcome = model.handle(name, args) }
        reload()
    }

    private func show(dark: Bool = false) {
        for (name, value) in model.listValues(dark: dark) + model.documentValues(dark: dark) { runtime.set(name, value) }
    }

    private func reload() {
        model.reload(searchChanged: false, sourcePending: false, previousEntry: nil)
        show()
    }

    private func element(_ id: String) -> Element? {
        if let found = runtime.element(id) { return found }
        for (list, count) in runtime.lists { runtime.showRows(0..<count, in: list) }
        return runtime.element(id)
    }

    private func perform(_ id: String, double: Bool = false) throws {
        let element = try XCTUnwrap(element(id), id)
        runtime.perform(action: try XCTUnwrap(double ? element.style.onDoubleTap : element.style.onTap), on: element)
        show()
    }

    func testKeysAndClicksSelectEntriesAndSkipHeaders() throws {
        let entries = model.rows.indices.filter { !model.rows[$0].isHeader }
        for (key, expected) in [("down", entries[1]), ("up", entries[0]), ("up", entries[0])] {
            XCTAssertTrue(runtime.handle("key", [.string(key), .list([])]))
            XCTAssertEqual(model.selectedRow, expected)
        }
        try perform("row-\(entries[1])")
        XCTAssertEqual(model.selected?.entry.name, "probeRight")
        try perform("row-\(entries[1])", double: true)
        guard case let .insert(entry, _) = outcome else { return XCTFail("no insertion") }
        XCTAssertEqual(entry.name, "probeRight")
        XCTAssertNil(element("row-0"))
        var selectable = 0
        runtime.root.forEachDescendant { if $0.style.selectable { selectable += 1 } }
        XCTAssertGreaterThanOrEqual(selectable, 3)
        XCTAssertEqual(model.handle("select", [.int(0)]), .none)
    }

    func testSearchTabsAndCloseDriveTheModel() throws {
        XCTAssertEqual(model.handle("query", [.string("probeR")]), .changed)
        show()
        XCTAssertEqual(model.visibleEntryNames, ["probeRight"])
        XCTAssertEqual(runtime.value(of: "countText"), .string("1 items"))
        for (index, tab) in LibraryBrowserState.filterTabs.enumerated() {
            try perform("lib.tab.\(index)")
            XCTAssertEqual(model.filter, tab.1)
        }
        try perform("lib.close")
        XCTAssertEqual(outcome, .close)
    }

    func testInsertNamesAMissingImportAndIsOffWithoutASelection() throws {
        model.data = LoomCompletionData(libraries: [LoomLibrary(name: "sample", summary: "Sample", functions: [LoomFunction("group.call", [], returnType: "string", summary: "Call")])], trust: .app)
        model.filter = .libraries
        reload()
        XCTAssertEqual(runtime.value(of: "insertTitle"), .string("Insert + import sample"))
        try perform("lib.insert")
        guard case .insert(_, missingImport: "sample") = outcome else { return XCTFail("no import") }
        XCTAssertEqual(model.handle("query", [.string("nothing has this name")]), .changed)
        show()
        XCTAssertEqual(runtime.value(of: "detail"), .null)
        XCTAssertEqual(runtime.value(of: "insertEnabled"), .bool(false))
        XCTAssertEqual(model.handle("insert", []), .none)
    }

    func testTheDividerIsDraggedAndDarkChangesTheColours() throws {
        runtime.set("area", ["width": 400, "height": 800])
        let divider = try XCTUnwrap(element("lib.divider"))
        runtime.perform(action: try XCTUnwrap(divider.style.onDrag), on: divider, arguments: [.double(0), .double(100), .bool(false), .double(1), .double(1), .double(0), .double(0), .bool(true), .list([])])
        XCTAssertEqual(runtime.value(of: "listHeight"), .double(500))
        for (dark, plate) in [(false, "#F7F7F8"), (true, "#141E28")] {
            show(dark: dark)
            XCTAssertEqual(runtime.value(of: "plate"), .string(plate))
        }
    }
}
