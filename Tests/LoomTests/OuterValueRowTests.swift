import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class OuterValueRowTests: XCTestCase {
    private static let components = """
    state y = 0
    state items = []
    state subs = []
    state picked = ""
    state draft = ""
    func shifted(value, by) = value + by
    component Badge(name) {
        let title = "badge " + name
        HStack {
            Text(title)
            if title != "badge b" { Text(name) }
        }
    }
    component Shift(name, by) {
        let sum = name + ":" + str(by)
        HStack { Text(sum) }
    }
    component Pick(name) {
        let title = "pick " + name
        HStack { Text(title); content }
    }

    """

    private static let rows: [(name: String, body: String)] = [
        ("does not read it", "HStack { Text(item.name); Badge(name: item.name) }"),
        ("reads it beside a component", "HStack { Text(item.name + str(t)); Badge(name: item.name) }"),
        ("reads it below a component", "VStack { Badge(name: item.name); HStack { HStack { Text(str(t)) }; HStack { Badge(name: item.name) } } }"),
        ("passes it to a component", "HStack { Badge(name: item.name); Shift(name: item.name, by: t) }"),
        ("reads it through a function", "HStack { Badge(name: item.name); Text(str(shifted(item.id, t))) }"),
        ("reads it inside a lambda", "HStack { Badge(name: item.name); Text(join(map(item.tags, tag => tag + str(t)), \",\")) }"),
        ("reads one field of a record", "HStack { Badge(name: item.name); Text(str(model.half)); Shift(name: \"whole\", by: model.whole) }"),
        ("binds it again", "VStack { Badge(name: item.name); let next = t + item.id; Text(str(next)); Shift(name: item.name, by: next) }"),
        ("binds it again unread", "VStack { let next = t + item.id; Badge(name: item.name); Shift(name: item.name, by: i) }"),
        ("shows a branch by it", "VStack { Badge(name: item.name); if t > item.id { Badge(name: \"over\") } else { Shift(name: \"under\", by: t) } }"),
        ("reads it in a closed branch", "VStack { Badge(name: item.name); if item.on { Shift(name: item.name, by: t) } }"),
        ("loops without it", "VStack { Text(str(t)); for tag, k in item.tags { Badge(name: tag + str(k)) } }"),
        ("reads it in an inner loop", "VStack { Badge(name: item.name); for tag in item.tags key tag { HStack { Badge(name: tag); Text(tag + str(t)) } } }"),
        ("reads it two loops down", "VStack { for tag in item.tags { VStack { Badge(name: tag); for n in range(2) { Text(tag + str(n + t)); Badge(name: tag) } } } }"),
        ("loops over a list made from it", "VStack { Badge(name: item.name); for n in range(t % 3) key n { Shift(name: item.name, by: n) } }"),
        ("reads the state beside it", "VStack { Text(str(t)); HStack { Badge(name: item.name + str(y)); Text(str(y)) } }"),
        ("shows a branch by the state beside it", "VStack { Text(str(t)); HStack { let next = y + item.id; if next > 5 { Badge(name: str(next)) } else { Text(item.name) } } }"),
        ("loops over the state beside it", "VStack { Text(str(t)); HStack { for n in range(y % 4) key n { Badge(name: item.name + str(n)) } } }"),
        ("reads it in an action", "HStack { Text(str(t)); Badge(name: item.name).onTap { picked = item.name + str(t) } }"),
        ("reads it in an action of a component", "HStack { Text(str(t)); Pick(name: item.name) { Text(\"go\").onTap { picked = item.name + str(t) + str(i) } } }"),
        ("reads it in an action of an inner loop", "VStack { Text(str(t)); for tag in item.tags { HStack { let label = tag + item.name; Text(label).onTap { picked = label + str(t) } } } }"),
        ("reads it only in an action", "VStack { Badge(name: item.name); HStack { let label = item.name; Text(label).onTap { picked = label + str(t) } } }"),
        ("has a field and an action", "VStack { Text(str(t)); HStack { let label = item.name; TextField(text: $draft); Text(draft).onTap { picked = label + draft + str(t) } } }"),
        ("tests it in an action", "VStack { Text(str(t)); HStack { let label = item.name; Text(label).onTap { if t > 1 { picked = label } else { picked = \"low\" + str(model.whole) } } } }"),
    ]

    private func source(_ body: String, lazy: Bool) -> String {
        let loop = "for item, i in items key item.id { \(body) }"
        return Self.components + """
        VStack {
            let t = floor(y / 2)
            let model = ["half": floor(t / 2), "whole": t, "fixed": 1]
            Text("header " + str(t))
            \(lazy ? "ScrollView { List { \(loop) } }" : loop)
        }
        """
    }

    private func item(_ id: Int, _ name: String, on: Bool = false, tags: [String] = ["x", "y"]) -> Value {
        .record(["id": .int(id), "name": .string(name), "on": .bool(on), "tags": .list(tags.map { .string($0) })])
    }

    private func children(_ e: Element) -> [Element] {
        e.lazyRows?.compactMap { $0 } ?? e.children
    }

    private func describe(_ e: Element) -> [String] {
        ["\(e.kind) \(e.key.text) \(e.style.text)"] + children(e).flatMap(describe)
    }

    private func elements(_ e: Element, where pick: (Element) -> Bool) -> [Element] {
        (pick(e) ? [e] : []) + children(e).flatMap { elements($0, where: pick) }
    }

    private func realizeAll(_ runtime: LoomRustSession) {
        var done = 0
        while done < runtime.lazyForEaches.count {
            let list = runtime.lazyForEaches[done]
            for row in 0..<list.rowCount where list.lazyRows?[row] == nil { runtime.realize(list, row: row) }
            done += 1
        }
        _ = runtime.flush()
        LoomHostLayout(measurer: ListDiffFuzzTests.Measurer()).placePage(runtime, in: CGSize(width: 400, height: 400))
    }

    private func state(_ runtime: LoomRustSession) throws -> [String: Value] {
        var state: [String: Value] = [:]
        for name in ["y", "items", "subs", "picked", "draft"] { state[name] = try XCTUnwrap(runtime.value(of: name)) }
        return state
    }

    private func picks(_ runtime: LoomRustSession) -> [Value?] {
        let before = runtime.value(of: "picked") ?? .null
        defer {
            runtime.set("picked", before)
            _ = runtime.flush()
        }
        return elements(runtime.root) { $0.style.onTap != nil }.map { element in
            runtime.set("picked", .string(""))
            runtime.perform(action: element.style.onTap ?? -1, on: element)
            return runtime.value(of: "picked")
        }
    }

    @discardableResult
    private func check(_ runtime: LoomRustSession, _ document: Document, _ message: String, line: UInt = #line) throws -> Bool {
        realizeAll(runtime)
        let fresh = LoomRustSession(document: document, initialState: try state(runtime), trust: .app)
        realizeAll(fresh)
        let same = describe(runtime.root) == describe(fresh.root)
        XCTAssertEqual(describe(runtime.root), describe(fresh.root), message, line: line)
        XCTAssertEqual(picks(runtime), picks(fresh), message, line: line)
        return same
    }

    func testRowsMatchAFreshListWhenAnOuterValueChanges() throws {
        for lazy in [false, true] {
            for (name, body) in Self.rows {
                let document = try LoomCompiler.compile(source(body, lazy: lazy))
                let runtime = LoomRustSession(document: document, initialState: ["items": .list([item(1, "a"), item(2, "b", on: true), item(3, "c")])], trust: .app)
                realizeAll(runtime)
                for y in [2, 3, 4, 9, 0, 6] {
                    runtime.set("y", .int(y))
                    _ = runtime.flush()
                    try check(runtime, document, "\(name), lazy \(lazy), y \(y)")
                }
                runtime.set("y", .int(8))
                runtime.set("items", .list([item(3, "c", on: true), item(1, "a", tags: ["y"]), item(4, "d"), item(2, "b")]))
                _ = runtime.flush()
                try check(runtime, document, "\(name), lazy \(lazy), moved")
                runtime.set("y", .int(10))
                XCTAssertTrue(runtime.applyListOps("items", [
                    .patch(key: .int(3), fields: ["on": .bool(false), "name": .string("C")]),
                    .insert(at: 1, record: item(5, "e", on: true)),
                    .remove(key: .int(1))
                ]))
                _ = runtime.flush()
                try check(runtime, document, "\(name), lazy \(lazy), list operations")
            }
        }
    }

    func testRowsThatReturnReadTheCurrentOuterValue() throws {
        for (name, body) in Self.rows {
            let document = try LoomCompiler.compile(source(body, lazy: true))
            let items = (0..<12).map { item($0, ["a", "b", "c"][$0 % 3], on: $0 % 2 == 0) }
            let runtime = LoomRustSession(document: document, initialState: ["items": .list(items)], trust: .app)
            let list = try XCTUnwrap(runtime.lazyForEaches.first)
            for row in 0..<6 { runtime.realize(list, row: row) }
            _ = runtime.flush()
            for step in 1...6 {
                runtime.unrealize(list, row: step - 1)
                runtime.set("y", .int(step * 2))
                _ = runtime.flush()
                runtime.realize(list, row: step + 5)
                runtime.set("y", .int(step * 2 + 4))
                _ = runtime.flush()
                if step % 2 == 0 { try check(runtime, document, "\(name), step \(step)") }
            }
        }
    }

    func testRandomChangesMatchAFreshList() throws {
        for lazy in [false, true] {
            for (index, row) in Self.rows.enumerated() {
                let document = try LoomCompiler.compile(source(row.body, lazy: lazy))
                var random = SplitMix(seed: UInt64(index * 2 + (lazy ? 1 : 0)))
                func below(_ n: Int) -> Int { Int(random.next() % UInt64(n)) }
                func anyItem(_ id: Int) -> Value {
                    item(id, ["a", "b", "c"][below(3)], on: below(2) == 0, tags: Array(["x", "y", "z"].shuffled(using: &random).prefix(below(4))))
                }
                var nextId = 4
                let runtime = LoomRustSession(document: document, initialState: ["items": .list((0..<4).map(anyItem))], trust: .app)
                realizeAll(runtime)
                for step in 0..<40 {
                    guard case let .list(items)? = runtime.value(of: "items") else { return XCTFail() }
                    if below(4) > 0 { runtime.set("y", .int(below(14))) }
                    switch below(7) {
                    case 0:
                        runtime.set("items", .list(items.shuffled(using: &random)))
                    case 1:
                        _ = runtime.applyListOps("items", [.insert(at: below(items.count + 1), record: anyItem(nextId))])
                        nextId += 1
                    case 2 where items.count > 1:
                        _ = runtime.applyListOps("items", [.remove(key: key(items[below(items.count)]))])
                    case 3 where !items.isEmpty:
                        _ = runtime.applyListOps("items", [.patch(key: key(items[below(items.count)]), fields: ["name": .string(["a", "b", "c"][below(3)]), "on": .bool(below(2) == 0)])])
                    case 4 where !items.isEmpty:
                        let id = key(items[below(items.count)])
                        _ = runtime.applyListOps("items", [.insert(at: 0, record: anyItem(nextId)), .update(key: id, record: anyItem(id.asInt ?? 0))])
                        nextId += 1
                    case 5 where !items.isEmpty && lazy:
                        let list = try XCTUnwrap(runtime.lazyForEaches.first)
                        runtime.unrealize(list, row: below(list.rowCount))
                    default:
                        break
                    }
                    _ = runtime.flush()
                    guard try check(runtime, document, "\(row.name), lazy \(lazy), step \(step)") else { return }
                }
            }
        }
    }

    private func key(_ item: Value) -> Value {
        guard case let .record(record) = item else { return .null }
        return record["id"] ?? .null
    }

    func testOnlyBindingsReadingTheOuterValueChange() throws {
        let body = """
        VStack {
            Text(str(t))
            HStack { HStack { Badge(name: item.name) } }
            for tag in item.tags { Badge(name: tag) }
            Shift(name: "read", by: t)
        }
        """
        for lazy in [false, true] {
            let document = try LoomCompiler.compile(source(body, lazy: lazy))
            let runtime = LoomRustSession(document: document, initialState: ["items": .list([item(1, "a"), item(2, "b")])], trust: .app)
            realizeAll(runtime)
            let list = try XCTUnwrap(elements(runtime.root) { $0.kind == .forEach }.first)
            let binds = children(list).flatMap { row in elements(row) { $0.kind == .bind } }
            let before = try binds.map { try XCTUnwrap($0.children.first?.locals.last) }
            runtime.set("y", .int(6))
            _ = runtime.flush()
            for (bind, previous) in zip(binds, before) {
                let reads = !elements(bind) { $0.style.text.hasPrefix("read:") }.isEmpty
                XCTAssertEqual(bind.locals.first, .int(3))
                XCTAssertEqual(try XCTUnwrap(bind.children.first?.locals.last) == previous, !reads, "\(describe(bind)), lazy \(lazy)")
            }
            XCTAssertEqual(binds.count, 8)
        }
    }

    private static let nested: [(name: String, body: String)] = [
        ("reads the item two loops down", "VStack { Text(str(t)); VStack { for s in LIST key s.id { HStack { for tag in s.tags key tag { Text(s.name + tag).onTap { picked = s.name + tag + str(t) } } } } } }"),
        ("binds the item above a loop", "VStack { Text(str(t)); for s, k in LIST key s.id { HStack { let label = item.name + s.name; for tag in s.tags key tag { Text(label + tag).onTap { picked = label + tag + str(k) + str(t) } } } } }"),
        ("passes the item to a component", "VStack { Badge(name: item.name + str(t)); for s, k in LIST key s.id { Pick(name: s.name) { Badge(name: s.name); Text(\"go\").onTap { picked = item.name + s.name + str(k + i) + str(t) } } } }"),
        ("shows the index", "VStack { Text(str(t)); for s, k in LIST key s.id { HStack { Text(s.name + str(k)); for tag in s.tags { Shift(name: tag, by: k) } } } }"),
        ("reads the outer value in the inner list", "VStack { for s in LIST key s.id { VStack { let sum = t + s.id; Badge(name: s.name); for tag in s.tags key tag { Text(tag + s.name + str(sum)) } } } }"),
        ("shows a branch by the item", "VStack { Text(str(t)); for s in LIST key s.id { VStack { if s.on { Badge(name: s.name) } else { for tag in s.tags { HStack { let label = s.name; Text(label + tag).onTap { picked = label + str(model.half) } } } } } } }"),
        ("reads the state beside the item", "VStack { Text(str(t)); HStack { for s in LIST key s.id { HStack { let next = y + s.id; Text(str(next)); for tag in s.tags key tag { Text(tag + s.name + str(next)) } } } } }"),
        ("loops lazily", "VStack { Text(str(t)); ScrollView { List { for s, k in LIST key s.id { HStack { Badge(name: s.name); for tag in s.tags key tag { Text(s.name + tag).onTap { picked = s.name + str(k) + str(t) } } } } } } }"),
        ("reads the outer row two loops down", "VStack { Text(str(t)); for tag in item.tags key tag { HStack { let label = tag + item.name; Text(label).onTap { picked = label + str(i) + str(t) }; for s in LIST key s.id { Text(label + s.name) } } } }"),
    ]
    private static let lists = ["subs", "filter(subs, s => s.on)", "sortBy(subs, s => s.name)", "filter(subs, s => s.id > item.id)"]

    func testInnerListOperationsMatchAFreshList() throws {
        let start = [item(1, "a", on: true), item(2, "b", on: true), item(3, "c", on: true)]
        let turns: [(name: String, ops: [LoomListOp])] = [
            ("insert and patch", [.insert(at: 0, record: item(9, "n", on: true)), .patch(key: .int(1), fields: ["name": .string("A"), "tags": .list([.string("x"), .string("z")])])]),
            ("insert and update", [.insert(at: 0, record: item(9, "n", on: true)), .update(key: .int(1), record: item(1, "A", on: true))]),
            ("same key again", [.remove(key: .int(1)), .insert(at: 2, record: item(1, "A", on: true))]),
            ("move and patch", [.move(key: .int(3), to: 0), .patch(key: .int(3), fields: ["name": .string("C")])]),
        ]
        for target in ["subs", "items"] {
            for (index, row) in Self.nested.enumerated() {
                for lazy in [false, true] {
                    let document = try LoomCompiler.compile(source(row.body.replacingOccurrences(of: "LIST", with: "subs"), lazy: lazy))
                    for turn in turns {
                        for outer in [false, true] {
                            let runtime = LoomRustSession(document: document, initialState: ["items": .list(start), "subs": .list(start)], trust: .app)
                            realizeAll(runtime)
                            if outer { runtime.set("y", .int(4)) }
                            XCTAssertTrue(runtime.applyListOps(target, turn.ops))
                            _ = runtime.flush()
                            try check(runtime, document, "\(index) \(row.name), lazy \(lazy), \(turn.name) in \(target), outer change \(outer)")
                        }
                    }
                }
            }
        }
    }

    func testRowsWithAnActionThatReadsTheIndexTakeTheNewItemOfTheSameKey() throws {
        let body = "VStack { for tag in item.tags key tag { Text(tag + item.name).onTap { picked = item.name + str(i) } } }"
        for lazy in [false, true] {
            let document = try LoomCompiler.compile(source(body, lazy: lazy))
            let runtime = LoomRustSession(document: document, initialState: ["items": .list((0..<8).map { item($0, "a") })], trust: .app)
            realizeAll(runtime)
            XCTAssertTrue(runtime.applyListOps("items", [.remove(key: .int(0)), .insert(at: 7, record: item(0, "b"))]))
            _ = runtime.flush()
            try check(runtime, document, "lazy \(lazy)")
        }
    }

    func testRandomChangesOfInnerAndOuterListsMatchAFreshList() throws {
        let steps = 10
        for (index, row) in Self.nested.enumerated() {
            for (which, list) in Self.lists.enumerated() {
                for lazy in [false, true] {
                    let document = try LoomCompiler.compile(source(row.body.replacingOccurrences(of: "LIST", with: list), lazy: lazy))
                    var random = SplitMix(seed: UInt64(index * 100 + which * 10 + (lazy ? 1 : 0)))
                    func below(_ n: Int) -> Int { Int(random.next() % UInt64(n)) }
                    func anyItem(_ id: Int) -> Value {
                        item(id, ["a", "b", "c"][below(3)], on: below(3) > 0, tags: Array(["x", "y", "z"].shuffled(using: &random).prefix(below(4))))
                    }
                    func anyOps(_ name: String) -> [LoomListOp] {
                        guard case let .list(items)? = runtime.value(of: name) else { return [] }
                        var ids = items.map { key($0).asInt ?? 0 }
                        var ops: [LoomListOp] = []
                        for _ in 0...below(3) {
                            let at = below(ids.count + 1)
                            guard at < ids.count, ids.count > 7 || below(4) > 0 else {
                                ops.append(.insert(at: at, record: anyItem(nextId)))
                                ids.insert(nextId, at: at)
                                nextId += 1
                                continue
                            }
                            let id = ids[at], to = below(ids.count)
                            switch below(5) {
                            case 0:
                                ops.append(.patch(key: .int(id), fields: ["name": .string(["a", "b", "c"][below(3)]), "on": .bool(below(3) > 0)]))
                            case 1:
                                ops.append(.update(key: .int(id), record: anyItem(id)))
                            case 2:
                                ops.append(.move(key: .int(id), to: to))
                                ids.insert(ids.remove(at: at), at: to)
                            case 3:
                                ops += [.remove(key: .int(id)), .insert(at: to, record: anyItem(id))]
                                ids.insert(ids.remove(at: at), at: to)
                            default:
                                ops.append(.remove(key: .int(id)))
                                ids.remove(at: at)
                            }
                        }
                        return ops
                    }
                    var nextId = 4
                    let runtime = LoomRustSession(document: document, initialState: ["items": .list((0..<3).map(anyItem)), "subs": .list((0..<4).map(anyItem))], trust: .app)
                    realizeAll(runtime)
                    for step in 0..<steps {
                        if below(3) > 0 { runtime.set("y", .int(below(14))) }
                        for name in ["subs", "items"] {
                            for _ in 0..<below(3) {
                                if below(10) == 0, case let .list(items)? = runtime.value(of: name) {
                                    runtime.set(name, .list(items.shuffled(using: &random)))
                                } else {
                                    _ = runtime.applyListOps(name, anyOps(name))
                                }
                            }
                        }
                        if lazy, below(4) == 0, let list = runtime.lazyForEaches.first, list.rowCount > 0 { runtime.unrealize(list, row: below(list.rowCount)) }
                        _ = runtime.flush()
                        guard try check(runtime, document, "\(row.name), \(list), lazy \(lazy), step \(step)") else { return }
                    }
                }
            }
        }
    }

    func testAChangedEnvironmentReachesARowWhoseListChangesWithIt() throws {
        let document = try LoomCompiler.compile("""
        VStack {
            let word = l10n("Word")
            for name, i in ["a", l10n("Other")] key i { HStack { Text(word); HStack { Text(l10n("Other") + name) } } }
        }
        """)
        let strings = DefaultEnvironment(strings: ["Word": "word", "Other": "other"])
        let runtime = LoomRustSession(document: document, environment: strings, trust: .app)
        _ = runtime.flush()
        strings.strings = ["Word": "wort", "Other": "andere"]
        runtime.refreshEnvironment()
        _ = runtime.flush()
        XCTAssertEqual(elements(runtime.root) { $0.kind == .text }.map(\.style.text), ["wort", "anderea", "wort", "andereandere"])
    }

    func testTheFirstChangeOfALongRowBodyTakesLinearTime() throws {
        func firstChange(_ count: Int) throws -> Double {
            let texts = (0..<count).map { "Text(item.name + \"\($0)\")" }.joined(separator: "\n")
            let document = try LoomCompiler.compile(source("VStack { Text(str(t)); if item.on { \(texts) } }", lazy: false))
            return (0..<5).map { _ in
                let runtime = LoomRustSession(document: document, initialState: ["items": .list([item(1, "a")])], trust: .app)
                runtime.set("y", .int(2))
                let start = DispatchTime.now().uptimeNanoseconds
                _ = runtime.flush()
                return Double(DispatchTime.now().uptimeNanoseconds - start)
            }.min() ?? 0
        }
        let short = try firstChange(1_000), long = try firstChange(8_000)
        XCTAssertLessThan(long / short, 16)
    }
}
