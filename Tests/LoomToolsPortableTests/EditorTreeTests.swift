import LoomCompiler
import LoomCore
@testable import LoomTools
import XCTest

final class EditorTreeModelTests: XCTestCase {
    func testRefreshUsesRootGenerationAndViewport() throws {
        let document = try LoomCompiler.compile("""
        state show = false
        VStack {
            if show { Text("Added") } else { Text("Before") }
        }
        """)
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .untrusted))
        let root = try XCTUnwrap(runtime.root)
        let generation = runtime.hierarchyGeneration
        var model = EditorTreeModel()

        XCTAssertEqual(model.reload(root: root, generation: generation, hasOffscreenRows: true), .hierarchy)
        XCTAssertTrue(model.initialExpansion(for: root) === root)
        XCTAssertEqual(model.reload(root: root, generation: generation, hasOffscreenRows: true), .cells)
        XCTAssertEqual(model.reload(root: root, generation: generation, hasOffscreenRows: false), .hierarchy)
        XCTAssertNil(model.initialExpansion(for: root))

        runtime.set("show", .bool(true))
        _ = runtime.flush()
        XCTAssertNotEqual(runtime.hierarchyGeneration, generation)
        XCTAssertEqual(model.reload(root: root, generation: runtime.hierarchyGeneration, hasOffscreenRows: true), .hierarchy)
        XCTAssertNil(model.initialExpansion(for: root))

        let replacement = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .untrusted))
        XCTAssertEqual(model.reload(root: replacement.root, generation: runtime.hierarchyGeneration, hasOffscreenRows: true), .hierarchy)
        XCTAssertTrue(model.initialExpansion(for: replacement.root) === replacement.root)
    }

    func testSelectionFollowsTheAttachedElementAndItsAncestors() throws {
        let document = try LoomCompiler.compile("""
        state show = true
        VStack {
            if show { Text("Selected").id("selected") } else { Text("Replacement") }
        }
        """)
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .untrusted))
        let root = try XCTUnwrap(runtime.root)
        let branch = try XCTUnwrap(root.children.first)
        let selected = try XCTUnwrap(branch.children.first)
        XCTAssertEqual(EditorTreeModel.label(selected), "text #selected")
        XCTAssertEqual(EditorTreeModel.ancestors(of: selected).map(ObjectIdentifier.init),
                       [ObjectIdentifier(root), ObjectIdentifier(branch)])
        XCTAssertTrue(EditorTreeModel.retainedSelection(selected, root: root) === selected)
        XCTAssertTrue(EditorTreeModel.retainedSelection(root, root: root) === root)

        runtime.set("show", .bool(false))
        _ = runtime.flush()
        XCTAssertNil(EditorTreeModel.retainedSelection(selected, root: root))
    }

    func testRowsUsePreorderWithAnExactLimitAndSharedFlags() throws {
        let document = try LoomCompiler.compile("""
        VStack {
            Text("First").id("first").hidden()
            HStack { Text("Nested").id("nested") }
            Text("Last").id("last")
        }
        """)
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .untrusted))
        let root = try XCTUnwrap(runtime.root)
        let rows = EditorTreeModel.rows(root: root, limit: 4) { element, index, depth in
            (element, index, depth)
        }
        XCTAssertEqual(rows.map { EditorTreeModel.label($0.0) }, ["vstack", "text #first", "hstack", "text #nested"])
        XCTAssertEqual(rows.map(\.1), [0, 1, 2, 3])
        XCTAssertEqual(rows.map(\.2), [0, 1, 1, 2])
        XCTAssertTrue(EditorTreeModel.rows(root: root, limit: 0) { element, _, _ in element }.isEmpty)

        let first = try XCTUnwrap(rows.dropFirst().first?.0)
        first.rendered = false
        XCTAssertEqual(EditorTreeModel.flags(first), "hidden")
        let nested = try XCTUnwrap(rows.last?.0)
        nested.rendered = false
        XCTAssertEqual(EditorTreeModel.flags(nested), "culled")
        nested.rendered = true
        XCTAssertEqual(EditorTreeModel.flags(nested), "")
    }
}
