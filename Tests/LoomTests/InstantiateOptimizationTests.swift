import XCTest
import LoomCompiler
import LoomCore

final class InstantiateOptimizationTests: XCTestCase {
    private final class Environment: LoomEnvironment {
        var localize: (String) -> String = { $0 }

        func localized(_ key: String) -> String { localize(key) }
    }

    func testInitialTreeHasOnlyLayoutPending() throws {
        let document = try LoomCompiler.compile("""
        state name = "world"
        VStack {
            Text(l10n("hello"))
            Text(name)
        }
        """)
        let environment = Environment()
        var calls: [String] = []
        environment.localize = {
            calls.append($0)
            return "Hello"
        }
        let runtime = LoomRustSession(document: try Document(data: document.encoded()), environment: environment)

        XCTAssertEqual(runtime.root.children.map(\.style.text), ["Hello", "world"])
        XCTAssertEqual(runtime.stats.elements, 3)
        XCTAssertEqual(calls, ["hello"])
        let created: Dirty = [.created, .paint, .layout]
        XCTAssertEqual(runtime.root.dirty, created)
        XCTAssertEqual(runtime.root.children.map(\.dirty), [created, created])
        XCTAssertTrue(runtime.root.children.allSatisfy { $0.parent === runtime.root })
        XCTAssertTrue(runtime.hasPendingChanges)
        let initial = runtime.flush()
        XCTAssertTrue(initial.needsLayout)
        XCTAssertTrue(initial.changed.isEmpty)
        XCTAssertTrue(initial.removed.isEmpty)
        XCTAssertFalse(runtime.hasPendingChanges)

        runtime.set("name", .string("Loom"))
        _ = runtime.flush()
        XCTAssertEqual(runtime.root.children.map(\.style.text), ["Hello", "Loom"])
    }

    func testRealizationReportsNestedChildrenInCreationOrder() throws {
        let document = try LoomCompiler.compile("""
        state rows = ["first"]
        ScrollView {
            List {
                for row in rows {
                    VStack {
                        HStack {
                            Text(row)
                            let label = row + "!"
                            Text(label)
                        }
                        Text("Last")
                    }
                }
            }
        }
        """)
        let runtime = LoomRustSession(document: try Document(data: document.encoded()))
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        XCTAssertTrue(runtime.flush().changed.isEmpty)
        XCTAssertTrue(list.children.isEmpty)

        let row = try XCTUnwrap(runtime.realize(list, row: 0))
        var descendants: [Element] = []
        row.forEachDescendant { descendants.append($0) }
        XCTAssertEqual(descendants.filter { $0.kind == .text }.map(\.style.text), ["first", "first!", "Last"])

        let update = runtime.flush()
        XCTAssertEqual(update.changed.map(\.kind), [.vstack, .hstack, .text, .bind, .text, .text])
        XCTAssertEqual(update.changed.map(ObjectIdentifier.init), descendants.map(ObjectIdentifier.init))
        XCTAssertTrue(update.needsLayout)
        XCTAssertTrue(update.removed.isEmpty)
    }

    func testRealizationReportsNewChildrenInOrderDuringHostReentry() throws {
        let document = try LoomCompiler.compile("""
        state rows = ["first"]
        ScrollView {
            List {
                for row in rows {
                    Text(row)
                    Text(l10n("second"))
                }
            }
        }
        """)
        let environment = Environment()
        let runtime = LoomRustSession(document: try Document(data: document.encoded()), environment: environment)
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        _ = runtime.flush()
        XCTAssertNil(runtime.realize(list, row: -1))
        XCTAssertNil(runtime.realize(list, row: 1))
        XCTAssertFalse(runtime.hasPendingChanges)
        XCTAssertEqual(list.rowCount, 1)
        list.dirty = []

        var calls: [String] = []
        environment.localize = { [weak runtime] key in
            calls.append(key)
            if let runtime {
                let partial = runtime.flush()
                XCTAssertTrue(partial.changed.isEmpty)
                XCTAssertFalse(partial.needsLayout)
                XCTAssertTrue(partial.removed.isEmpty)
            }
            return "Second"
        }

        let row = try XCTUnwrap(runtime.realize(list, row: 0))
        XCTAssertEqual(calls, ["second"])
        XCTAssertEqual(row.children.map(\.style.text), ["first", "Second"])
        let children = row.children
        let created: Dirty = [.created, .paint, .layout]
        XCTAssertEqual(row.children.map(\.dirty), [created, created])
        XCTAssertTrue(row.children.allSatisfy { $0.parent === row })
        XCTAssertTrue(runtime.realize(list, row: 0) === row)
        let update = runtime.flush()
        XCTAssertTrue(update.needsLayout)
        XCTAssertEqual(update.changed.map(ObjectIdentifier.init), ([list] + children).map(ObjectIdentifier.init))
        XCTAssertEqual(row.children.map(ObjectIdentifier.init), children.map(ObjectIdentifier.init))
        XCTAssertTrue(update.removed.isEmpty)
    }

    func testTrustedConditionalReportsReplacementDuringHostReentry() throws {
        let document = try LoomCompiler.compile("""
        state show = false
        state name = "First"
        VStack {
            if show {
                VStack {
                    HStack {
                        Text(name)
                        let label = name + "!"
                        Text(label)
                    }
                    Text(l10n("second"))
                }
            } else {
                Text("Before")
            }
        }
        """)
        let environment = Environment()
        let runtime = LoomRustSession(document: try Document(data: document.encoded()), environment: environment, trust: .app)
        let conditional = try XCTUnwrap(runtime.root.children.first)
        let previous = try XCTUnwrap(conditional.children.first)
        XCTAssertEqual(previous.style.text, "Before")
        XCTAssertTrue(runtime.flush().changed.isEmpty)
        conditional.dirty = []

        var calls: [String] = []
        environment.localize = { [weak runtime] key in
            calls.append(key)
            if let runtime {
                let partial = runtime.flush()
                XCTAssertTrue(partial.changed.isEmpty)
                XCTAssertTrue(partial.removed.isEmpty)
                XCTAssertFalse(partial.needsLayout)
            }
            return "Second"
        }

        runtime.set("show", .bool(true))
        let update = runtime.flush()
        XCTAssertEqual(calls, ["second"])
        var descendants: [Element] = []
        conditional.forEachDescendant { descendants.append($0) }
        XCTAssertEqual(descendants.filter { $0.kind == .text }.map(\.style.text), ["First", "First!", "Second"])
        XCTAssertEqual(descendants.map(\.kind), [.vstack, .hstack, .text, .bind, .text, .text])
        XCTAssertTrue(conditional.children.allSatisfy { $0.parent === conditional })
        XCTAssertNil(previous.parent)
        XCTAssertTrue(update.needsLayout)
        XCTAssertEqual(update.changed.map(ObjectIdentifier.init), ([conditional] + descendants).map(ObjectIdentifier.init), "\(update.changed.map(\.kind))")
        XCTAssertEqual(update.removed.map(ObjectIdentifier.init), [ObjectIdentifier(previous)])
    }
}
