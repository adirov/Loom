import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class IntegerOrderingTests: XCTestCase {
    func testKernelMatchesVMForDynamicRounding() throws {
        let large = (1 << 53) + 1
        let inputs: [Value] = [.int(.min), .int(-large), .int(large), .int(.max), .double(-1.5), .bool(true), .null]
        for fn in [Builtin.round, .floor, .ceil] {
            let expression = Expr(code: [.slot(0), .call(fn, 1)])
            let kernel = try XCTUnwrap(Kernel.build(0, [expression]))
            for input in inputs {
                var steps = 0
                let expected = VM.eval(expression, slots: [input], locals: [], env: nil)
                XCTAssertEqual(kernel.run([input], ValueBuffer([]), nil, [expression], &steps), expected, "\(fn) \(input)")
            }
        }
    }

    func testIntegerPowersAreExact() throws {
        let expression = Expr(code: [.slot(0), .slot(1), .call(.pow, 2)])
        let kernel = try XCTUnwrap(Kernel.build(0, [expression]))
        let cases: [(Int, Int, Value)] = [
            (10, 18, .int(1_000_000_000_000_000_000)), (3, 39, .int(4_052_555_153_018_976_267)), (-3, 39, .int(-4_052_555_153_018_976_267)),
            (2, 62, .int(1 << 62)), (-2, 63, .int(.min)), (2, 63, .double(9_223_372_036_854_775_808)), (.min, 1, .int(.min)),
            (0, 0, .int(1)), (1, .max, .int(1)), (-1, .max, .int(-1)), (0, .max, .int(0)), (2, -1, .double(0.5)), (0, -1, .null)
        ]
        for (base, exponent, expected) in cases {
            let slots: [Value] = [.int(base), .int(exponent)]
            var steps = 0
            XCTAssertEqual(VM.eval(expression, slots: slots, locals: [], env: nil), expected, "\(base) \(exponent)")
            XCTAssertEqual(kernel.run(slots, ValueBuffer([]), nil, [expression], &steps), expected, "\(base) \(exponent)")
        }
    }

    func testNegatingTheSmallestIntegerOverflowsToADouble() throws {
        let negation = Expr(code: [.slot(0), .unary(.neg)])
        let floored = Expr(code: [.slot(0), .unary(.neg), .call(.floor, 1)])
        let cases: [(Int, Value)] = [
            (.min, .double(9_223_372_036_854_775_808)), (.min + 1, .int(.max)), (.max, .int(-.max)), (-1, .int(1)), (0, .int(0)),
        ]
        for expression in [negation, floored] {
            let tree = try XCTUnwrap(FastTree.build(expression.code))
            let kernels = try [true, false].map { try XCTUnwrap(Kernel.build(0, [expression], speculate: $0)) }
            for (input, expected) in cases {
                let slots: [Value] = [.int(input)]
                XCTAssertEqual(VM.eval(expression, slots: slots, locals: [], env: nil), expected, "vm \(input)")
                var treeSteps = 0
                XCTAssertEqual(tree.eval(slots, ValueBuffer([]), nil, &treeSteps), expected, "tree \(input)")
                for kernel in kernels {
                    var steps = 0
                    XCTAssertEqual(kernel.run(slots, ValueBuffer([]), nil, [expression], &steps), expected, "kernel \(input)")
                }
            }
        }
        let constant = Expr(code: [.push(.int(.min)), .unary(.neg)])
        var steps = 0
        let folded = try XCTUnwrap(Kernel.build(0, [constant]))
        XCTAssertEqual(folded.run([], ValueBuffer([]), nil, [constant], &steps), .double(9_223_372_036_854_775_808))
    }

    func testRoundingPreservesExactIntegerInputs() {
        let large = (1 << 53) + 1
        for fn in [Builtin.round, .floor, .ceil] {
            let expression = Expr(code: [.slot(0), .call(fn, 1)])
            for value in [Int.min, -large, large, Int.max] {
                XCTAssertEqual(VM.eval(expression, slots: [.int(value)], locals: [], env: nil), .int(value), "\(fn) \(value)")
            }
            XCTAssertEqual(VM.eval(expression, slots: [.double(-1.5)], locals: [], env: nil), .int(fn == .ceil ? -1 : -2))
        }
    }

    func testSortByPreservesStableIntegerRanksAndMixedKeyFallback() {
        let sort = Expr(code: [.slot(0), .each(.sortBy, 0, 0)])
        let field = Expr(code: [.local(0), .field("rank")])
        let large = 1 << 53
        let ranks = [Int.min, large + 1, -1, 0, Int.max, large, 1, large + 1]
        for count in [0, 1, 63, 64, 65, 513] {
            for change in [0, count / 2, count - 1, count] {
                var keys = (0..<count).map { Value.int(ranks[$0 % ranks.count]) }
                if keys.indices.contains(change) { keys[change] = .double(Double(large)) }
                let rows = keys.indices.map { Value.record(["rank": keys[$0], "id": .int($0)]) }
                let expected = keys.indices.sorted { (VM.compare(keys[$0], keys[$1]) ?? 0) < 0 }.map { rows[$0] }
                var work = 0
                let result = VM.eval(sort, slots: [.list(rows)], locals: [], env: nil, program: [field], work: &work)
                XCTAssertEqual(result, .list(expected))
                XCTAssertEqual(work, 2 + 2 * count)
            }
        }
    }

    func testSortByFieldRespectsLocalsStringCostsAndWorkLimit() {
        let sort = Expr(code: [.slot(0), .each(.sortBy, 0, 1)])
        let field = Expr(code: [.local(1), .field("count")])
        let long = Value.string(String(repeating: "a", count: 64))
        let short = Value.string("ab")
        let record = Value.record(["count": .int(2)])
        let rows: [Value] = [long, short, record, .string("x")]
        var work = 0
        let result = VM.eval(sort, slots: [.list(rows)], locals: [.int(3)], env: nil, program: [field], work: &work)
        XCTAssertEqual(result, .list([.string("x"), short, record, long]))
        XCTAssertEqual(work, 12)
        let captured = Expr(code: [.local(0), .field("count")])
        XCTAssertEqual(VM.eval(sort, slots: [.list(rows)], locals: [short], env: nil, program: [captured]), .list(rows))
        work = 0
        let tooMany = [Value](repeating: long, count: VM.stepLimit / 4)
        XCTAssertEqual(VM.eval(sort, slots: [.list(tooMany)], locals: [], env: nil, program: [field], work: &work), .null)
        XCTAssertEqual(work, VM.stepLimit + 2)
    }

    func testSortByComputedAndTextKeysKeepsTheOriginalRows() {
        let sort = Expr(code: [.slot(0), .each(.sortBy, 0, 0)])
        let rows: [Value] = [
            .record(["id": .int(1), "rank": .int(1), "name": .string("é")]),
            .record(["id": .int(2), "rank": .int(4), "name": .string("a")]),
            .record(["id": .int(3), "rank": .int(4), "name": .string("e\u{301}")])
        ]
        func ordered(_ code: [Instr]) -> Value {
            VM.eval(sort, slots: [.list(rows)], locals: [], env: nil, program: [Expr(code: code)])
        }
        XCTAssertEqual(ordered([.local(0), .field("rank"), .unary(.neg)]), .list([rows[1], rows[2], rows[0]]))
        XCTAssertEqual(ordered([.local(1), .unary(.neg)]), .list([rows[2], rows[1], rows[0]]))
        XCTAssertEqual(ordered([.local(0), .field("name")]), .list([rows[1], rows[0], rows[2]]))
    }

    func testSortByKeepsSourceOrderForTiesAcrossProjectionEdits() throws {
        let doc = try LoomCompiler.compile("""
        state rows = []
        ScrollView { List { for row in sortBy(rows, r => r.rank) key row.id { Text(row.id) } } }
        """)
        let sort = Expr(code: [.slot(0), .each(.sortBy, 0, 0)])
        let key = Expr(code: [.local(0), .field("rank")])
        let large = 1 << 53
        let cases: [[Value]] = [
            [.int(.max), .int(.min), 0, .int(.max), -1, .int(.min)],
            ["é", "z", "e\u{301}", "a", "z", "é"],
            [.int(large + 1), .double(Double(large)), .int(large), .double(-0.5), .int(large + 1)],
            [30, 10, .null, 20, .null, 5]
        ]
        for ranks in cases {
            func row(_ i: Int) -> Value {
                .record(["id": .int(i), "rank": ranks[i]])
            }
            var indices = Array(ranks.indices.dropLast())
            let runtime = LoomRuntime(document: doc, initialState: ["rows": .list(indices.map(row))], trust: .app)
            _ = runtime.flush()
            let list = try XCTUnwrap(runtime.lazyForEaches.first)
            func verify() {
                let expected = indices.sorted { VM.sortOrder(ranks[$0], ranks[$1]) < 0 }.map(row)
                let result = VM.eval(sort, slots: [.list(indices.map(row))], locals: [], env: nil, program: [key])
                XCTAssertEqual(result, .list(expected))
                let projected = runtime.rowTextSources(list, range: 0..<list.rowCount)?.rows.map { $0[$0.count - 2] }
                XCTAssertEqual(projected, expected)
            }
            let last = indices.count
            XCTAssertTrue(runtime.applyListOps("rows", [.insert(at: last, record: row(last))]))
            indices.append(last)
            _ = runtime.flush()
            verify()
            XCTAssertTrue(runtime.applyListOps("rows", [.move(key: .int(last), to: 0, from: last)]))
            indices.insert(indices.removeLast(), at: 0)
            _ = runtime.flush()
            verify()
        }
    }

    func testOrderingAndSelectionOfLargeIdentifiers() throws {
        let runtime = try loomRuntime("""
        state output = nil
        on run(ids, rows) {
            output = [sort(ids), sortBy(rows, r => r.id), minBy(rows, r => r.id), maxBy(rows, r => r.id)]
        }
        Text("")
        """, trust: .app)
        let lo = Value.int(9_007_199_254_740_992)
        let hi = Value.int(9_007_199_254_740_993)
        let loRow = Value.record(["id": lo, "name": .string("earlier")])
        let hiRow = Value.record(["id": hi, "name": .string("later")])
        let args: [Value] = [.list([.int(.max), .int(Int.max - 1), hi, lo, .double(9_007_199_254_740_991)]), .list([hiRow, loRow])]
        XCTAssertTrue(runtime.handle("run", args))
        XCTAssertEqual(runtime.value(of: "output"), .list([
            .list([.double(9_007_199_254_740_991), lo, hi, .int(Int.max - 1), .int(.max)]),
            .list([loRow, hiRow]), loRow, hiRow
        ]))
    }

    func testRuntimeAndKernelAgreeOnMixedNumericOrdering() throws {
        let doc = try LoomCompiler.compile("""
        state output = nil
        on run(low, high) {
            output = [low < high, low <= high, low > high, low >= high, low == high, low != high,
                      min(high, low), max(low, high)]
        }
        Text("")
        """)
        let runtime = LoomRuntime(document: doc, trust: .app)
        let handler = try XCTUnwrap(doc.handlers.first(where: { $0.name == "run" }))
        guard case let .set(_, index)? = doc.actions[Int(handler.action)].ops.first else { return XCTFail("Expected a state assignment") }
        let kernel = try XCTUnwrap(Kernel.build(Int(index), doc.exprs))
        let large = 9_007_199_254_740_992
        let pairs: [(Value, Value)] = [
            (.int(large), .int(large + 1)),
            (.double(Double(large)), .int(large + 1)),
            (.int(-large - 1), .double(Double(-large))),
            (.int(.max), .double(Double(Int.max))),
            (.int(.min), .int(Int.min + 1)),
            (.int(-2), .double(-1.5)),
            (.double(1.5), .int(2)),
        ]
        for (low, high) in pairs {
            let response = Value.list([.bool(true), .bool(true), .bool(false), .bool(false), .bool(false), .bool(true), low, high])
            let args = [low, high]
            XCTAssertTrue(runtime.handle("run", args))
            XCTAssertEqual(runtime.value(of: "output"), response)
            var steps = 0
            XCTAssertEqual(kernel.run(runtime.slots, ValueBuffer(args), nil, doc.exprs, &steps), response)
        }
    }

    func testWarmedRuntimeKeepsItsIntegerComparisonsExact() throws {
        let runtime = try loomRuntime("""
        state output = nil
        on run(low, high) {
            output = low < high && high > low && !(low >= high) && !(high <= low)
        }
        Text("")
        """, trust: .app)
        for i in 0..<320 {
            XCTAssertTrue(runtime.handle("run", [.int(i), .int(i + 1)]))
        }
        XCTAssertEqual(runtime.value(of: "output"), .bool(true))
        let values = [Int.min, -(1 << 53) - 1, 1 << 53, Int.max - 1]
        for low in values {
            XCTAssertTrue(runtime.handle("run", [.int(low), .int(low + 1)]))
            XCTAssertEqual(runtime.value(of: "output"), .bool(true), "pair starting at \(low)")
        }
    }
}
