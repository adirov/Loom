import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class FirstListChangeTests: XCTestCase {
    private enum Layout: CaseIterable {
        case plain, lazy, unplaced, headers

        var isLazy: Bool { self != .plain }
    }

    private struct Model: Equatable {
        var items: [Value]
        var tint = "a"
        var other = 0
        var made = 10

        mutating func make(_ name: String) -> Value {
            made += 1
            return FirstListChangeTests.item(made, name)
        }

        mutating func insert(_ item: Value, at index: Int) -> LoomListOp {
            items.insert(item, at: index)
            return .insert(at: index, record: item)
        }

        mutating func remove(at index: Int) -> LoomListOp {
            .remove(key: FirstListChangeTests.id(items.remove(at: index)), at: index)
        }

        mutating func move(_ index: Int, to target: Int) -> LoomListOp {
            let item = items.remove(at: index)
            items.insert(item, at: target)
            return .move(key: FirstListChangeTests.id(item), to: target, from: index)
        }

        mutating func update(at index: Int, _ item: Value) -> LoomListOp {
            items[index] = item
            return .update(key: FirstListChangeTests.id(item), record: item, at: index)
        }
    }

    private static let bodies = [
        "HStack { Text(item.name); Text(item.note) }",
        "HStack { Text(item.name + shade); Text(item.note) }",
        "HStack { Text(str(i)); Text(item.name) }",
        "HStack { Text(item.name).onTap { picked = [i, item.name] } }",
        "HStack { Text(str(i) + item.name).onTap { picked = [i, item.name] } }",
        "HStack { let label = item.name + \"!\"; Text(label).onTap { picked = [label, shade, i] } }",
        "HStack { let label = item.name + shade; Text(label).onTap { picked = [label, i] } }",
        "VStack { for tag in item.tags { Text(tag).onTap { picked = [tag, item.name, shade, i] } } }",
        "VStack { for tag in item.tags key tag { HStack { let label = tag + shade; Text(label + str(i)) } } }",
        "VStack { if item.on { let label = item.name; Text(label).onTap { picked = [label, shade] } } else { Text(shade) } }",
        "VStack { for tag in item.tags { if other > 1 { Text(tag + str(other)) } else { Text(tag).onTap { picked = [tag, shade, i] } } } }",
        "HStack { Text(join(map(item.tags, tag => tag + shade), \",\")); Text(item.name) }",
    ]

    private static let changes: [(name: String, apply: (inout Model) -> Void)] = [
        ("append", { $0.items.append($0.make("new")) }),
        ("insert first", { $0.items.insert($0.make("top"), at: 0) }),
        ("edit", { $0.items[1] = item(2, "edited", on: false, tags: ["z", "x"]) }),
        ("rename", { $0.items[1] = item(2, "renamed", on: false) }),
        ("move up", { $0.items.insert($0.items.removeLast(), at: 0) }),
        ("remove", { $0.items.remove(at: 1) }),
        ("remove last", { $0.items.removeLast() }),
        ("equal items", { $0.items = $0.items.map(copy) }),
        ("outer value", { $0.tint += "b" }),
        ("other state", { $0.other += 2 }),
        ("append with outer value", { $0.items.append($0.make("late")); $0.tint += "c" }),
        ("edit with outer value", { $0.items[0] = item(1, "both"); $0.tint += "d" }),
        ("append with other state", { $0.items.append($0.make("late")); $0.other += 2 }),
        ("move with other state", { $0.items.swapAt(0, 2); $0.other += 1 }),
    ]

    private static let batches: [(name: String, apply: (inout Model) -> [LoomListOp])] = [
        ("append", { [$0.insert($0.make("new"), at: $0.items.count)] }),
        ("insert first", { [$0.insert($0.make("top"), at: 0)] }),
        ("insert before the last", { [$0.insert($0.make("late"), at: $0.items.count - 1)] }),
        ("remove first", { [$0.remove(at: 0)] }),
        ("remove before the last", { [$0.remove(at: $0.items.count - 2)] }),
        ("remove last", { [$0.remove(at: $0.items.count - 1)] }),
        ("move up", { [$0.move($0.items.count - 1, to: 0)] }),
        ("move down", { [$0.move(1, to: 3)] }),
        ("update", { [$0.update(at: 2, item(3, "edited", on: false, tags: ["z", "x"]))] }),
        ("replace", { [$0.remove(at: 1), $0.insert(item(2, "again"), at: 4)] }),
        ("replace the last", { [$0.remove(at: $0.items.count - 1), $0.insert($0.make("new"), at: $0.items.count)] }),
        ("insert and remove the last", { [$0.insert($0.make("new"), at: $0.items.count - 1), $0.remove(at: $0.items.count - 1)] }),
        ("last up by one", { [$0.remove(at: $0.items.count - 1), $0.remove(at: $0.items.count - 1), $0.insert(item(9, "back"), at: $0.items.count)] }),
        ("last behind a new one", { [$0.remove(at: $0.items.count - 1), $0.insert($0.make("new"), at: $0.items.count), $0.insert(item(9, "back"), at: $0.items.count)] }),
        ("append two", { [$0.insert($0.make("one"), at: $0.items.count), $0.insert($0.make("two"), at: $0.items.count)] }),
        ("append and update", { [$0.insert($0.make("new"), at: $0.items.count), $0.update(at: 0, item(1, "first", tags: ["w"]))] }),
        ("move and update", { [$0.move(5, to: 0), $0.update(at: 0, item(6, "moved", on: false))] }),
        ("several", { [$0.insert($0.make("top"), at: 0), $0.remove(at: 3), $0.move(2, to: 6), $0.update(at: 1, item(1, "one more")), $0.insert($0.make("end"), at: $0.items.count)] }),
        ("append with outer value", { $0.tint += "e"; return [$0.insert($0.make("new"), at: $0.items.count)] }),
        ("append with other state", { $0.other += 2; return [$0.insert($0.make("new"), at: $0.items.count)] }),
        ("insert first with other state", { $0.other += 2; return [$0.insert($0.make("top"), at: 0)] }),
        ("outer value", { $0.tint += "f"; return [] }),
    ]

    private static func item(_ id: Int, _ name: String, on: Bool = true, tags: [String] = ["x", "y"]) -> Value {
        .record(["id": .int(id), "name": .string(name), "note": .string("n" + name), "on": .bool(on), "tags": .list(tags.map { .string($0) })])
    }

    private static func id(_ item: Value) -> Value {
        guard case let .record(record) = item else { return .null }
        return record["id"] ?? .null
    }

    private static func copy(_ value: Value) -> Value {
        guard case let .record(record) = value else { return value }
        return .record(LoomRecord(Dictionary(uniqueKeysWithValues: record.map { ($0.key, $0.value) })))
    }

    private static let start = Model(items: [item(1, "one"), item(2, "two", on: false), item(3, "three", tags: ["q"]), item(4, "four")])

    private static let long = Model(items: (1...9).map { item($0, "row \($0)", on: $0 % 2 == 1) }, made: 20)

    private func document(_ body: String, _ layout: Layout, items: String = "items") throws -> Document {
        let header = layout == .headers ? "if i % 3 == 0 { Text(\"head \" + str(item.id)).sticky() }" : ""
        let loop = "for item, i in \(items) key item.id { VStack { \(header); \(body) } }"
        return try LoomCompiler.compile("""
        state items = []
        state tint = "a"
        state other = 0
        state picked = nil
        VStack {
            let shade = tint + "-"
            \(layout.isLazy ? "ScrollView { List { \(loop) } }" : loop)
        }
        """)
    }

    private func open(_ document: Document, _ model: Model, _ layout: Layout) -> LoomRuntime {
        let runtime = LoomRuntime(document: document, initialState: ["items": .list(model.items), "tint": .string(model.tint), "other": .int(model.other)], trust: .app)
        settle(runtime, layout)
        return runtime
    }

    private func settle(_ runtime: LoomRuntime, _ layout: Layout) {
        _ = runtime.flush()
        for list in runtime.lazyForEaches {
            for row in 0..<list.rowCount where list.lazyRows?[row] == nil { runtime.realize(list, row: row) }
        }
        _ = runtime.flush()
        if layout != .unplaced { LoomHostLayout(measurer: ListDiffFuzzTests.Measurer()).placePage(runtime, in: CGSize(width: 300, height: 400)) }
    }

    private func change(_ runtime: LoomRuntime, from old: Model, to new: Model, _ layout: Layout) {
        if old.items != new.items || old == new { runtime.set("items", .list(new.items)) }
        runtime.set("tint", .string(new.tint))
        runtime.set("other", .int(new.other))
        settle(runtime, layout)
    }

    private func apply(_ operations: [LoomListOp], to runtime: LoomRuntime, _ model: Model, _ layout: Layout) {
        XCTAssertEqual(runtime.applyListOps("items", operations), !operations.isEmpty)
        XCTAssertEqual(runtime.value(of: "items"), .list(model.items))
        runtime.set("tint", .string(model.tint))
        runtime.set("other", .int(model.other))
        settle(runtime, layout)
    }

    private func shown(_ element: Element) -> [Element] {
        element.lazyRows?.compactMap { $0 } ?? element.children
    }

    private func targets(_ element: Element) -> [Element] {
        (element.style.onTap == nil ? [] : [element]) + shown(element).flatMap(targets)
    }

    private func describe(_ element: Element, _ layout: Layout, _ comparesLocals: Bool) -> [String] {
        let frame = layout.isLazy ? "" : "\(element.frame)"
        let locals = comparesLocals ? "\(Array(element.locals).map(\.text))" : ""
        return ["\(element.kind) \(element.key.text) \(element.style.text) \(frame) \(locals)"] + shown(element).flatMap { describe($0, layout, comparesLocals) }
    }

    private func picks(_ runtime: LoomRuntime) -> [Value?] {
        targets(runtime.root).map { target in
            runtime.set("picked", .null)
            runtime.perform(action: target.style.onTap ?? -1, on: target)
            return runtime.value(of: "picked")
        }
    }

    private func check(_ runtime: LoomRuntime, _ document: Document, _ model: Model, _ layout: Layout, comparesLocals: Bool = true, _ message: String) -> Bool {
        let fresh = open(document, model, layout)
        let views = describe(runtime.root, layout, comparesLocals), freshViews = describe(fresh.root, layout, comparesLocals)
        XCTAssertEqual(views, freshViews, message)
        let picked = picks(runtime), freshPicked = picks(fresh)
        XCTAssertEqual(picked, freshPicked, message)
        return views == freshViews && picked == freshPicked
    }

    private func walkedLists(_ runtime: LoomRuntime, _ name: String = "rowTemplates") throws -> Int {
        let answers = try XCTUnwrap(Mirror(reflecting: runtime).descendant(name))
        return Mirror(reflecting: answers).children.count
    }

    func testTwoChangesOfAListMatchAFreshScreen() throws {
        let later = Self.changes.filter { ["append", "edit", "move up", "outer value"].contains($0.name) }
        XCTAssertEqual(later.count, 4)
        for layout in Layout.allCases {
            for body in Self.bodies {
                let document = try document(body, layout)
                for first in Self.changes {
                    var changed = Self.start
                    first.apply(&changed)
                    for (round, second) in later.enumerated() {
                        let runtime = open(document, Self.start, layout)
                        change(runtime, from: Self.start, to: changed, layout)
                        if round == 0 {
                            guard check(runtime, document, changed, layout, "\(layout), \(body), \(first.name)") else { return }
                        }
                        var model = changed
                        second.apply(&model)
                        change(runtime, from: changed, to: model, layout)
                        guard check(runtime, document, model, layout, "\(layout), \(body), \(first.name), \(second.name)") else { return }
                    }
                }
            }
        }
    }

    func testRowsAreOnlyExaminedWhenAShownOuterValueChanges() throws {
        for layout in Layout.allCases {
            for body in Self.bodies {
                let document = try document(body, layout)
                for name in ["append", "rename", "remove last", "equal items"] where name != "rename" || !body.contains("for tag") {
                    let change = try XCTUnwrap(Self.changes.first { $0.name == name })
                    var model = Self.start
                    let runtime = open(document, model, layout)
                    let old = model
                    change.apply(&model)
                    self.change(runtime, from: old, to: model, layout)
                    XCTAssertEqual(try walkedLists(runtime), 0, "\(layout), \(body), \(name)")
                    let next = model
                    model.tint += "z"
                    self.change(runtime, from: next, to: model, layout)
                    guard body.contains("+ shade") || body.contains("Text(shade)") else { continue }
                    XCTAssertGreaterThan(try walkedLists(runtime), 0, "\(layout), \(body), \(name)")
                }
            }
        }
    }

    func testAChangedRecordMovingByKeySkipsUnchangedFields() throws {
        for layout in Layout.allCases {
            func evaluations(_ labels: String, sorted: Bool) throws -> Int {
                let document = try document("""
                VStack {
                    let label = item.name + "!"
                    Text(label)
                    Text(shade)
                    Text(str(i))
                    Text(item[other == 1 ? "note" : "name"])
                    for tag in item.tags { Text(tag).onTap { picked = [item.name, i, shade, tag, label] } }
                    \(labels)
                }
                """, layout, items: sorted ? "sortBy(items, row => row.name)" : "items")
                let runtime = open(document, Self.long, layout)
                var model = Self.long
                model.items[1] = Self.item(2, "edited", on: false)
                let before = runtime.stats.evaluations
                if sorted {
                    apply([.patch(key: .int(2), fields: ["name": "edited", "note": "nedited"], at: 1)], to: runtime, model, layout)
                } else {
                    model.items.swapAt(0, 1)
                    model.tint = "b"
                    model.other = 1
                    change(runtime, from: Self.long, to: model, layout)
                }
                let count = runtime.stats.evaluations - before
                _ = check(runtime, document, model, layout, "\(layout), sorted: \(sorted)")
                return count
            }
            let stable = (0..<12).map { "Text(str(item.id + \($0)))" }.joined(separator: "\n")
            for sorted in [false, true] {
                XCTAssertEqual(try evaluations(stable, sorted: sorted), try evaluations("", sorted: sorted), "\(layout), sorted: \(sorted)")
            }
        }
    }

    func testTwoBatchesOfListOperationsMatchAFreshScreen() throws {
        let later = Self.batches.filter { ["append", "insert first", "move down", "outer value"].contains($0.name) }
        XCTAssertEqual(later.count, 4)
        for layout in Layout.allCases {
            for body in Self.bodies {
                let document = try document(body, layout)
                for first in Self.batches {
                    var changed = Self.long
                    let operations = first.apply(&changed)
                    for (round, second) in later.enumerated() {
                        let runtime = open(document, Self.long, layout)
                        apply(operations, to: runtime, changed, layout)
                        if round == 0 {
                            guard check(runtime, document, changed, layout, comparesLocals: false, "\(layout), \(body), \(first.name)") else { return }
                        }
                        var model = changed
                        let next = second.apply(&model)
                        apply(next, to: runtime, model, layout)
                        guard check(runtime, document, model, layout, comparesLocals: false, "\(layout), \(body), \(first.name), \(second.name)") else { return }
                    }
                }
            }
        }
    }

    func testRowsAreNotExaminedWhenAnOperationMovesNoRow() throws {
        let answers = ["rowTemplates", "indexReaders", "indexActionReaders"]
        for layout in Layout.allCases {
            for body in Self.bodies {
                let document = try document(body, layout)
                for name in ["append", "append two", "remove last", "replace the last", "insert and remove the last", "update", "append with other state"] where name != "update" || !body.contains("for tag") {
                    let batch = try XCTUnwrap(Self.batches.first { $0.name == name })
                    var model = Self.long
                    let runtime = open(document, model, layout)
                    let operations = batch.apply(&model)
                    apply(operations, to: runtime, model, layout)
                    for answer in answers {
                        XCTAssertEqual(try walkedLists(runtime, answer), 0, "\(answer), \(layout), \(body), \(name)")
                    }
                    guard layout != .unplaced else { continue }
                    let first = model.insert(model.make("top"), at: 0)
                    apply([first], to: runtime, model, layout)
                    XCTAssertGreaterThan(try walkedLists(runtime, "indexReaders"), 0, "\(layout), \(body), \(name)")
                }
            }
        }
    }
}
