import LoomCompiler
@testable import LoomCore
import XCTest

final class RevealSearchTests: XCTestCase {
    private struct Randomness {
        var seed: UInt64

        mutating func below(_ count: Int) -> Int {
            seed = seed &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Int((seed >> 33) % UInt64(count))
        }

        mutating func pick<T>(_ values: [T]) -> T { values[below(values.count)] }
    }

    func testNestedLookupUsesTheDisplayedItems() throws {
        let libraries = LoomLibraries([LoomLibrary(name: "probe", summary: "Items", functions: [
            LoomFunction("cells", ["section"], kind: .pure, access: .public, summary: "Cells")
        ])])
        var reads = 0
        libraries.implement("probe.cells") { _ in reads += 1; return ["first", "second"] }
        let runtime = LoomRustSession(document: try LoomCompiler.compile(#"""
        import probe
        List {
            for section in range(5) key section {
                LazyGrid(columns: 1) {
                    for item in probe.cells(section) key item { Text(item).id("item-" + item) }
                }
            }
        }
        """#, libraries: libraries), libraries: libraries, trust: .app)
        let outer = try XCTUnwrap(runtime.lazyForEaches.first)
        runtime.realize(outer, row: 3)
        let inner = try XCTUnwrap(runtime.lazyForEaches.first { $0 !== outer })
        reads = 0
        XCTAssertEqual(runtime.realizeRow(withId: "item-second", in: inner).flatMap(runtime.rowKey), "second")
        XCTAssertEqual(reads, 0)
    }

    func testAJumpToAFarRowReadsNoCellsOfTheRowsBeforeIt() throws {
        let libraries = LoomLibraries([LoomLibrary(name: "probe", summary: "Sections", functions: ["title", "cells"].map {
            LoomFunction($0, ["section"], kind: .pure, access: .public, summary: "A part of a section")
        })])
        var reads: [Int] = []
        libraries.implement("probe.title") { reads.append($0[0].asInt ?? -1); return "title" }
        libraries.implement("probe.cells") { reads.append($0[0].asInt ?? -1); return ["1", "2", "3"] }
        for id in [#""a." + section + "." + item"#, #""a.\(section).\(item)""#, #"start + item"#, #"mark + section + "." + str(item)"#] {
            let runtime = LoomRustSession(document: try LoomCompiler.compile(#"""
            import probe
            state mark = "a."
            state sections = range(50)
            component Cell(section, start, item) {
                let cell = \#(id)
                Text(item).id(cell)
            }
            List {
                for section in sections key section {
                    let start = "a." + section + "."
                    VStack {
                        Text("Header").id("header")
                        if probe.title(section) != "" { Text("Title").id("title." + probe.title(section)) }
                        LazyGrid(columns: 1) {
                            for line in range(3) key line {
                                HStack {
                                    for item in probe.cells(section) key item { Cell(section: section, start: start, item: item) }
                                    if line == 2 { Text("More").id("more.\(section)") }
                                }
                            }
                        }
                    }.id("set_" + section)
                }
            }
            """#, libraries: libraries), libraries: libraries, trust: .app)
            reads = []
            XCTAssertEqual(runtime.realizeRow(withId: "set_40").flatMap(runtime.rowKey), 40, id)
            XCTAssertEqual(Set(reads).subtracting([40]), [], id)
            reads = []
            XCTAssertNil(runtime.realizeRow(withId: "none"), id)
            XCTAssertEqual(reads, [], id)
            XCTAssertEqual(runtime.realizeRow(withId: "a.30.2").flatMap(runtime.rowKey), 30, id)
            XCTAssertEqual(Set(reads), [30], id)
        }
    }

    func testASearchThatCanSkipNothingReadsNoMoreThanBefore() throws {
        for (id, cells, more) in [(#"row.kind + "." + cell"#, 1, 0), (#"mark + "." + cell"#, 3, 1)] {
            let evaluations = try [LoomTrust.app, .untrusted].map { trust -> Int in
                let runtime = LoomRustSession(document: try LoomCompiler.compile("""
                state mark = "k"
                state rows = []
                List { for row in rows key row.key { VStack { for cell in range(\(cells)) key cell { Text("Cell").id(\(id)) } } } }
                """), initialState: ["rows": .list((0..<20).map { .record(["key": .int($0), "kind": "k"]) })], trust: trust)
                let before = runtime.stats.evaluations
                XCTAssertNil(runtime.realizeRow(withId: "k.none"), id)
                return runtime.stats.evaluations - before
            }
            XCTAssertEqual(evaluations[0], evaluations[1] + more, id)
        }
    }

    func testARowAtTheEndOfALongChoiceIsFound() throws {
        let kinds = (0..<40).map { "if row == \($0) { Text(\"Row\").id(\"row-\" + row) }" }.joined(separator: " else ")
        let runtime = LoomRustSession(document: try LoomCompiler.compile("List { for row in range(40) key row { \(kinds) } }"), trust: .app)
        for row in [39, 35, 1] { XCTAssertEqual(runtime.realizeRow(withId: "row-\(row)").flatMap(runtime.rowKey), .int(row)) }
    }

    func testAnIDThatLosesOrChangesItsStartIsFound() throws {
        func key(of asked: String, _ id: String, _ start: Value, _ cells: [Value]) throws -> Value? {
            let rows: [Value] = [.record(["key": 0, "start": "other", "cells": ["1", "2"]]), .record(["key": 1, "start": start, "cells": .list(cells)])]
            let runtime = LoomRustSession(document: try LoomCompiler.compile("""
            state rows = []
            List { for row in rows key row.key { VStack { for cell in row.cells { VStack { Text("Cell").id(\(id)) }.id("fixed") } } } }
            """), initialState: ["rows": .list(rows)], trust: .app)
            return runtime.realizeRow(withId: asked).flatMap(runtime.rowKey)
        }
        let long = Value.string(String(repeating: "s", count: VM.stringLimit - 2))
        XCTAssertEqual(try key(of: "x2", #""a." + row.start + "." + cell"#, long, ["x1", "x2"]), 1)
        XCTAssertEqual(try key(of: "2", #""a." + row.start + cell + cell"#, long, ["1", "2"]), 1)
        XCTAssertEqual(try key(of: "K2", "row.start + cell", "\u{212A}", ["1", "2"]), 1)
        XCTAssertEqual(try key(of: "\u{E9}2", "row.start + cell", "e", ["1", "\u{301}2"]), 1)
        XCTAssertEqual(try key(of: "\u{E9}2", #""e" + cell"#, .null, ["1", "\u{301}2"]), 1)
        XCTAssertEqual(try key(of: "3", "row.start + cell", 1, [1, 2]), 1)
        XCTAssertEqual(try key(of: "2", "row.start + cell", .null, ["1", "2"]), 1)
        XCTAssertEqual(try key(of: "", "row.start + cell", "", ["1", ""]), 1)
        XCTAssertEqual(try key(of: "", #""a" + row.start + cell"#, long, ["1", "22"]), 1)
        XCTAssertEqual(try key(of: "true", "row.start == cell", "a", ["b", "a"]), 1)
        XCTAssertEqual(try key(of: "true2", #"(row.start == (cell == "1" ? "x" : "a")) + cell"#, "a", ["1", "2"]), 1)
        XCTAssertEqual(try key(of: "fixed", #""a." + row.start + cell"#, "b", ["1", "2"]), 0)
        XCTAssertEqual(try key(of: "other2", "row.start + cell", "other", ["1", "2"]), 0)
        XCTAssertNil(try key(of: "other3", "row.start + cell", "other", ["1", "2"]))
    }

    private func ids(below element: Element) -> [String] {
        (element.style.id.isEmpty ? [] : [element.style.id]) + element.children.flatMap(ids)
    }

    private func builtRows(_ runtime: LoomRustSession) -> [[Bool]] {
        runtime.lazyForEaches.map { ($0.lazyRows ?? []).map { $0 != nil } }
    }

    private func place(of row: Element?, in runtime: LoomRustSession) -> [Int]? {
        guard let row, let list = runtime.lazyForEaches.firstIndex(where: { $0 === row.parent }) else { return nil }
        return [list, runtime.lazyForEaches[list].lazyRows?.firstIndex { $0 === row } ?? -1]
    }

    func testRandomListsGiveTheRowOfTheSearchThatReadsEveryID() throws {
        var random = Randomness(seed: 7), names = 0
        func name(_ kind: String) -> String {
            names += 1
            return "\(kind)\(names)"
        }
        func id(_ records: [String], _ texts: [String]) -> String {
            let start = random.pick(["a.", "u.", "a", "set_", "e", "\u{212A}", ""]), one = random.pick(records), other = random.pick(records)
            var forms: [String] = [
                #""\#(start)1""#, #"\#(one).id"#, #"\#(one).n"#, #""\#(start)" + \#(one).id"#, #""\#(start)\(\#(one).id)""#,
                #""\#(start)" + \#(one).id + "." + \#(other).id"#, #""\(\#(one).id).\(\#(other).id)""#, #"mark + \#(one).id"#, #"mark + \#(one).id + \#(other).id"#,
            ]
            forms += [
                #"dotted(\#(one).id, \#(other).id)"#, #"(\#(one).flag ? "\#(start)1" : \#(other).id)"#, #""\#(start)" + (\#(one).flag ? \#(other).id : "1")"#,
                #"(\#(one).missing ?? \#(other).id)"#, #"str(\#(one).n) + "." + \#(other).id"#, #"\#(one).n + \#(other).n"#, #""\#(start)" + dotted(\#(one).id, \#(other).n)"#,
            ]
            for text in texts { forms += [text, #""\#(start)" + \#(text)"#, #"\#(text) + "." + \#(one).id"#] }
            return random.pick(forms)
        }
        func block(_ depth: Int, _ records: [String], _ texts: [String]) -> String {
            var texts = texts, lines: [String] = []
            for _ in 0...random.below(3) {
                switch random.below(depth == 0 ? 4 : 11) {
                case 0, 1: lines.append(#"Text("x").id(\#(id(records, texts)))"#)
                case 2, 3:
                    let text = name("text")
                    lines.append("let \(text) = \(id(records, texts))")
                    texts.append(text)
                case 4: lines.append("VStack {\n\(block(depth - 1, records, texts))\n}.id(\(id(records, texts)))")
                case 5: lines.append("HStack {\n\(block(depth - 1, records, texts))\n}")
                case 6, 7:
                    let condition = random.pick(["\(random.pick(records)).flag", "\(random.pick(records)).n > 1", "\(id(records, texts)) == \"a.1\""])
                    lines.append("if \(condition) {\n\(block(depth - 1, records, texts))\n} else {\n\(block(depth - 1, records, texts))\n}")
                case 8:
                    let at = name("at")
                    lines.append("for \(at) in range(\(random.pick(records)).n) key \(at) {\n\(block(depth - 1, records, texts + [at]))\n}")
                case 9:
                    let cell = name("cell"), at = name("at")
                    lines.append("LazyGrid(columns: 2) {\nfor \(cell), \(at) in \(random.pick(records)).cells key \(cell).key {\n\(block(depth - 1, records + [cell], texts + [at]))\n}\n}")
                default:
                    let cell = name("cell")
                    lines.append("for \(cell) in \(random.pick(records)).cells key \(cell).key {\n\(block(depth - 1, records + [cell], texts))\n}")
                }
            }
            return (lines + [#"Text("end")"#]).joined(separator: "\n")
        }
        func list() -> String {
            let section = name("section"), at = name("at"), items = random.pick(["sections", "sections", "filter(sections, x => x.flag)", "sortBy(sections, x => x.n)"])
            let content = block(2 + random.below(2), [section], [at]), pinned = random.pick(["", ".section(\(section).flag).sticky()"])
            return "ScrollView {\n\(random.pick(["List", "LazyGrid(columns: 2)"])) {\nfor \(section), \(at) in \(items) key \(section).key {\nVStack {\n\(content)\n}\(pinned)\n}\n}\n}"
        }
        func record(_ key: Int, _ depth: Int) -> Value {
            let ids: [Value] = ["", "a", "a.", "1", "a.1", "u.", "u.1", ".", "e", "\u{301}1", "\u{E9}1", "\u{212A}", "K", "set_1", .null, 1, 2, true]
            let cells = (0..<(depth == 0 ? 0 : random.below(4))).map { record($0, depth - 1) }
            return .record(["key": .int(key), "id": random.pick(ids), "n": .int(random.below(3)), "flag": .bool(random.below(2) == 0), "cells": .list(cells)])
        }

        let count = 12, others = ["", "a", "a.1", "u.1", "set_1", "K", "\u{E9}1", "none"]
        let path = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("Fixtures/reveal-rows.txt")
        var reference = try String(contentsOf: path, encoding: .utf8).split(whereSeparator: { $0.isWhitespace }).compactMap { Int($0) }.makeIterator()
        var found = 0, missing = 0, evaluations = [0, 0]
        for _ in 0..<150 {
            let views = random.below(2) == 0 ? list() : "ViewThatFits {\n\(list()).frame(width: 600)\n\(list())\n}"
            let source = "state sections = []\nstate mark = \"a.\"\nfunc dotted(a, b) = a + \".\" + b\n" + views
            let document: Document
            do { document = try LoomCompiler.compile(source) } catch { return XCTFail("\(error)\n\(source)") }
            var state: [String: Value] = ["sections": .list((0..<count).map { record($0, 2) })]
            func runtime(_ trust: LoomTrust) -> LoomRustSession {
                let runtime = LoomRustSession(document: document, initialState: state, trust: trust)
                LoomHostLayout(measurer: FixedMeasurer()).placePage(runtime, in: CGSize(width: 200, height: 30))
                return runtime
            }
            func everyID() -> [String] {
                let whole = runtime(.app)
                for _ in 0..<4 {
                    for list in whole.lazyForEaches { for row in (list.lazyRows ?? []).indices { whole.realize(list, row: row) } }
                }
                return ids(below: whole.root)
            }
            let runtimes = [runtime(.app), runtime(.untrusted)]
            for row in (0..<4).map({ _ in random.below(count) }) {
                for runtime in runtimes { for list in runtime.lazyForEaches { runtime.realize(list, row: row) } }
            }
            var known = others + everyID()
            for _ in 0..<12 {
                switch random.below(8) {
                case 0:
                    let from = random.below(count), to = random.below(count)
                    for runtime in runtimes { for list in runtime.lazyForEaches { _ = runtime.moveRow(list, from: from, to: to) } }
                case 1:
                    let change = random.below(2) == 0 ? ("mark", Value.string(random.pick(["u.", "a", ""]))) : ("sections", .list((0..<count).map { record($0, 2) }))
                    state[change.0] = change.1
                    for runtime in runtimes { runtime.set(change.0, change.1) }
                    known = others + everyID()
                default: break
                }
                for runtime in runtimes { _ = runtime.flush() }
                XCTAssertEqual(ids(below: runtimes[0].root), ids(below: runtimes[1].root), source)
                let pick = random.pick(random.below(3) == 0 ? others : known), asked = random.below(6) == 0 ? pick + "1" : pick
                let before = runtimes.map(\.stats.evaluations), rows = runtimes.map { $0.realizeRow(withId: asked) }
                let expected = place(of: rows[1], in: runtimes[1]).map { $0[0] * count + $0[1] } ?? -1
                XCTAssertEqual(reference.next(), expected, "\(asked.debugDescription)\n\(source)")
                XCTAssertEqual(place(of: rows[0], in: runtimes[0]), place(of: rows[1], in: runtimes[1]), "\(asked.debugDescription)\n\(source)")
                XCTAssertEqual(builtRows(runtimes[0]), builtRows(runtimes[1]), "\(asked.debugDescription)\n\(source)")
                guard let place = place(of: rows[1], in: runtimes[1]) else {
                    missing += 1
                    for (index, runtime) in runtimes.enumerated() { evaluations[index] += runtime.stats.evaluations - before[index] }
                    continue
                }
                found += 1
                guard random.below(3) > 0 else { continue }
                for runtime in runtimes { runtime.unrealize(runtime.lazyForEaches[place[0]], row: place[1]) }
            }
            XCTAssertNil(runtimes[1].exceeded, source)
        }
        XCTAssertNil(reference.next())
        XCTAssertGreaterThan(found, 400)
        XCTAssertGreaterThan(missing, 400)
        XCTAssertLessThan(evaluations[0], evaluations[1])
    }
}
