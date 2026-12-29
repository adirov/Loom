import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class ShortCircuitTests: XCTestCase {
    final class CountingEnvironment: LoomEnvironment {
        var calls = 0
        func localized(_ key: String) -> String { key }
        func host(_ index: Int32, _ args: [Value]) -> Value {
            calls += 1
            return args.first ?? .null
        }
    }

    static let operators: [BinaryOp] = [.and, .or, .coalesce]

    static let values: [Value] = [
        .null, .bool(false), .bool(true), .int(0), .int(1), .int(-4), .double(0), .double(-0.0), .double(2.5), .double(.nan),
        .string(""), .string("s"), .list([]), .list([.int(1)]), .record([:]), .record(["a": .int(1)]),
    ]

    static func eager(_ code: [Instr]) -> [Instr] {
        var code = code
        while let pc = code.lastIndex(where: { if case .shortCircuit = $0 { return true } else { return false } }) {
            guard case let .shortCircuit(op, target) = code[pc] else { break }
            let end = Int(target)
            func moved(_ jump: Int32, inside: Bool) -> Int32 {
                let to = Int(jump)
                if to <= pc { return jump }
                if to < end { return jump - 1 }
                if to == end { return inside ? jump - 1 : jump }
                return jump
            }
            var out: [Instr] = []
            for (i, instruction) in code.enumerated() where i != pc {
                let inside = i > pc && i < end
                switch instruction {
                case let .jump(t): out.append(.jump(moved(t, inside: inside)))
                case let .jumpIfFalse(t): out.append(.jumpIfFalse(moved(t, inside: inside)))
                case let .shortCircuit(o, t): out.append(.shortCircuit(o, moved(t, inside: inside)))
                default: out.append(instruction)
                }
                if i == end - 1 { out.append(.binary(op)) }
            }
            code = out
        }
        return code
    }

    static func shortCircuits(_ code: [Instr]) -> Int {
        code.filter { if case .shortCircuit = $0 { return true } else { return false } }.count
    }

    func testOnlyComputedRightSidesShortCircuit() throws {
        let doc = try LoomCompiler.compile("""
        state a = false
        state b = ["x": 1]
        state c = nil
        Text(a && b)
        Text(a || b.x)
        Text(c ?? 1)
        Text(a && count(b) > 0)
        Text(a || upper(c) == "X")
        Text(c ?? b.x + 1)
        Text(c ?? [])
        """)
        let codes = doc.exprs.map(\.code)
        XCTAssertTrue(codes.contains([.slot(0), .slot(1), .binary(.and)]))
        XCTAssertTrue(codes.contains([.slot(0), .slot(1), .field("x"), .binary(.or)]))
        XCTAssertTrue(codes.contains([.slot(2), .push(.int(1)), .binary(.coalesce)]))
        XCTAssertTrue(codes.contains([.slot(0), .shortCircuit(.and, 6), .slot(1), .call(.count, 1), .push(.int(0)), .binary(.gt)]))
        XCTAssertTrue(codes.contains([.slot(0), .shortCircuit(.or, 6), .slot(2), .call(.upper, 1), .push(.string("X")), .binary(.eq)]))
        XCTAssertTrue(codes.contains([.slot(2), .shortCircuit(.coalesce, 6), .slot(1), .field("x"), .push(.int(1)), .binary(.add)]))
        XCTAssertTrue(codes.contains([.slot(2), .makeList(0), .binary(.coalesce)]))
        for code in codes {
            for (pc, instruction) in code.enumerated() {
                guard case let .shortCircuit(_, target) = instruction else { continue }
                XCTAssertGreaterThan(Int(target), pc + 1)
                XCTAssertLessThanOrEqual(Int(target), code.count)
            }
        }
    }

    func testTheRightSideIsNotEvaluated() throws {
        for op in ShortCircuitTests.operators {
            let code: [Instr] = [.local(0), .shortCircuit(op, 5), .local(1), .push(.int(1)), .host(0, 2)]
            let program = [Expr(code: code)]
            for left in ShortCircuitTests.values {
                let decided = op == .and ? !left.isTruthy : op == .or ? left.isTruthy : !left.isNull
                let locals: [Value] = [left, .int(7)]
                let expected = decided ? left : .int(7)

                let vm = CountingEnvironment()
                XCTAssertTrue(same(VM.eval(program[0], slots: [], locals: locals, env: vm, program: program), expected))
                XCTAssertEqual(vm.calls, decided ? 0 : 1, "VM \(op) \(left)")
            }
        }
    }

    func testCompiledRightSidesAreNotEvaluatedInTheRuntime() throws {
        let libraries = LoomLibraries([LoomLibrary(name: "probe", summary: "Counts calls", functions: [
            LoomFunction("cost", ["x"], kind: .pure, access: .public, summary: "Cost")
        ])])
        var calls = 0
        libraries.implement("probe.cost") { args in
            calls += 1
            return args.first ?? .null
        }
        let document = try LoomCompiler.compile(#"""
        import probe
        state gate = false
        state open = true
        state known = 1
        state tick = 0
        func costly(x) = probe.cost(x) > 0
        VStack {
            for i in range(300) {
                Text("\(gate && probe.cost(i + tick) > 0) \(open || probe.cost(i) > 0) \(known ?? probe.cost(i))")
                Text("\(gate && costly(i + tick)) \(open || costly(i)) \(known ?? costly(i))")
            }
        }
        """#, libraries: libraries)
        calls = 0
        let runtime = LoomTestPage(document: document, libraries: libraries, trust: .app)
        runtime.flush()
        for tick in 1...24 {
            runtime.set("tick", .int(tick))
            runtime.flush()
        }
        XCTAssertEqual(calls, 0)
        runtime.set("gate", .bool(true))
        runtime.flush()
        XCTAssertEqual(calls, 600)
    }

    func testResultsAndTypesMatchTheEagerOperators() throws {
        let rights: [[Instr]] = [
            [.local(1)],
            [.local(1), .makeList(1), .push(.int(0)), .index],
            [.local(1), .unary(.not), .unary(.not), .jumpIfFalse(8), .local(1), .jump(9), .local(1)],
        ]
        var compared = 0
        for op in ShortCircuitTests.operators {
            for right in rights {
                let lazy: [Instr] = [.local(0), .shortCircuit(op, Int32(2 + right.count))] + right
                let program = [Expr(code: lazy)]
                for left in ShortCircuitTests.values {
                    for value in ShortCircuitTests.values {
                        let locals = [left, value]
                        let expected = VM.eval(Expr(code: [.local(0), .local(1), .binary(op)]), slots: [], locals: locals, env: nil)
                        var vmSteps = 0
                        let vm = VM.eval(program[0], slots: [], locals: locals, env: nil, program: program, work: &vmSteps)
                        XCTAssertTrue(same(vm, expected), "VM \(op) \(left) \(value): \(vm) vs \(expected)")
                        compared += 1
                    }
                }
            }
        }
        XCTAssertEqual(compared, 3 * 3 * 16 * 16)
    }

    static let expressions = [
        "a && b",
        "a && count(list) > 1",
        "a || upper(s) == \"S\"",
        "t ?? upper(s)",
        "t ?? (a ? n : s)",
        "a && b && n > 1 && count(list) > 0",
        "a || b || n > 1 || count(list) > 0",
        "a && (b || n * 2 > 3) && t ?? s",
        "(a || b) && (n > 0 || count(list) > 2) ? \"y\" : \"n\"",
        "(a ? b && n > 0 : t ?? count(list)) || s",
        "!(a && n % 2 == 0) || rec.inner.value > 1 && b",
        "rec.missing ?? rec.inner.value + n",
        "list.count > 0 && list.first > 0 && list.last ?? 0 > 1",
        "\"\\(a && n > 1) \\(b || s.count > 2) \\(t ?? count(list) + 1)\"",
        "map(list, x => x > 1 && x % 2 == 0 || x == n)",
        "any(list, x => a && x > n) || all(list, x => x ?? 0 > -1)",
        "pick(n) && pick(n + 1) || pick(n - 1) ?? n",
        "count(filter(list, x => b || x > n)) > 0 && t ?? \"none\"",
    ]

    static func source(_ expressions: [String]) -> String {
        """
        state a = false
        state b = true
        state n = 1
        state s = ""
        state t = nil
        state list = []
        state rec = ["inner": ["value": 1]]
        func pick(x) = x % 3 == 0 ? nil : x % 3 == 1 && x > 0
        VStack {
            \(expressions.enumerated().map { "Text(\($0.element)).id(\"e\($0.offset)\")" }.joined(separator: "\n    "))
        }
        """
    }

    static func states() -> [[String: Value]] {
        var out: [[String: Value]] = []
        let picks: [Value] = [.null, .bool(false), .bool(true), .int(0), .int(2), .double(2.5), .string(""), .string("s"), .list([]), .list([.int(3), .int(-1)])]
        for k in 0..<40 {
            out.append([
                "a": picks[k % picks.count],
                "b": picks[(k / 2 + 3) % picks.count],
                "n": k % 5 == 4 ? .double(1.5) : .int(k % 7 - 2),
                "s": .string(String(repeating: "s", count: k % 4)),
                "t": k % 3 == 0 ? .null : picks[(k + 5) % picks.count],
                "list": .list((0..<(k % 4)).map { .int($0 * (k % 3) - 1) }),
                "rec": k % 6 == 5 ? .null : .record(["inner": .record(["value": .int(k % 3)])]),
            ])
        }
        return out
    }

    func testCompiledExpressionsMatchTheEagerProgram() throws {
        let doc = try LoomCompiler.compile(ShortCircuitTests.source(ShortCircuitTests.expressions))
        let lazy = doc.exprs
        let eager = lazy.map { Expr(code: ShortCircuitTests.eager($0.code)) }
        XCTAssertGreaterThan(lazy.map { ShortCircuitTests.shortCircuits($0.code) }.reduce(0, +), 20)
        XCTAssertEqual(eager.map { ShortCircuitTests.shortCircuits($0.code) }.reduce(0, +), 0)
        for (index, expression) in lazy.enumerated() {
            for state in ShortCircuitTests.states() {
                let slots = doc.state.map { state[$0.name] ?? $0.initial }
                for locals in [[Value](), [.int(2), .int(1)], [.null, .string("x")]] {
                    var eagerSteps = 0, lazySteps = 0
                    let expected = VM.eval(eager[index], slots: slots, locals: locals, env: nil, program: eager, work: &eagerSteps)
                    let got = VM.eval(expression, slots: slots, locals: locals, env: nil, program: lazy, work: &lazySteps)
                    XCTAssertTrue(same(got, expected), "expr \(index) \(state): \(got) vs \(expected)")
                    XCTAssertLessThanOrEqual(lazySteps, eagerSteps)
                }
            }
        }
    }

    func testTheKernelSuiteMatchesItsEagerProgram() throws {
        let doc = try LoomCompiler.compile(KernelTests.source)
        let rt = LoomTestPage(document: doc, trust: .app)
        rt.flush()
        let eager = doc.exprs.map { Expr(code: ShortCircuitTests.eager($0.code)) }
        XCTAssertGreaterThan(doc.exprs.map { ShortCircuitTests.shortCircuits($0.code) }.reduce(0, +), 0)
        for i in doc.exprs.indices {
            for args in KernelTests.arguments {
                let expected = VM.eval(eager[i], slots: rt.slots, locals: args, env: nil, program: eager)
                let got = VM.eval(doc.exprs[i], slots: rt.slots, locals: args, env: nil, program: doc.exprs)
                XCTAssertTrue(same(got, expected), "expr \(i) args \(args): \(got.text) vs \(expected.text)")
            }
        }
    }

    func testTheUIFollowsTheLeftSideWhenItFlips() throws {
        let expressions = [
            "gate && label(value + i) != \"\" ? label(value + i) : \"off\"",
            "gate || label(value) == \"v\"",
            "fallback ?? label(value * 2)",
            "gate && (value > 2 || count(names) > value) && names[i % 2] ?? \"-\"",
            "gate && value * 2 + i > 5 ? \"big\" : \"small\"",
            "fallback ?? (value > 2 ? \"hi\" : \"lo\")",
        ]
        let doc = try LoomCompiler.compile("""
        state gate = false
        state value = 1
        state fallback = nil
        state names = ["x", "y"]
        func label(x) = "v\\(x)"
        VStack(spacing: 1) {
            for i in range(120) {
                \(expressions.map { "Text(\($0))" }.joined(separator: "\n            "))
            }
        }
        """)
        let steps: [(String, Value)] = [
            ("value", .int(2)), ("gate", .bool(true)), ("value", .int(3)), ("value", .int(4)), ("gate", .bool(false)),
            ("value", .int(5)), ("fallback", .string("f")), ("value", .int(6)), ("gate", .bool(true)), ("fallback", .null),
            ("names", .list([.string("p")])), ("value", .int(1)), ("gate", .null), ("value", .int(0)), ("gate", .int(2)),
        ]
        let runtime = LoomTestPage(document: doc, trust: .app)
        runtime.flush()
        var state: [String: Value] = [:]
        for round in 0..<3 {
            for (name, value) in steps {
                runtime.set(name, value)
                runtime.flush()
                state[name] = value
                let fresh = LoomTestPage(document: doc, initialState: state)
                XCTAssertEqual(texts(runtime.root), texts(fresh.root), "round \(round) after \(name) = \(value)")
            }
        }
    }

    func testFormat10IsWrittenOnlyForShortCircuits() throws {
        func version(_ data: Data) -> UInt16 { UInt16(data[4]) | UInt16(data[5]) << 8 }
        let plain = try LoomCompiler.compile(#"state a = false\#nstate b = 1\#nText("\(a && b) \(a ?? 2)")"#).encoded()
        XCTAssertLessThan(version(plain), 10)
        let lazy = try LoomCompiler.compile(#"state a = false\#nstate b = 1\#nText("\(a && b > 0)")"#)
        let data = lazy.encoded()
        XCTAssertEqual(version(data), 10)
        let decoded = try Document(data: data)
        XCTAssertEqual(decoded, lazy)
        XCTAssertEqual(decoded.encoded(), data)
        var older = data
        older[4] = 9
        XCTAssertThrowsError(try Document(data: older))
    }

    func testCorruptShortCircuitsAreRejected() throws {
        let lazy = try LoomCompiler.compile(#"state a = false\#nstate b = 1\#nText("\(a && b > 0)")"#)
        let index = try XCTUnwrap(lazy.exprs.firstIndex { ShortCircuitTests.shortCircuits($0.code) > 0 })
        var backwards = lazy
        backwards.exprs[index] = Expr(code: [.slot(0), .shortCircuit(.and, 0), .slot(1)])
        XCTAssertThrowsError(try Document(data: backwards.encoded()))
        var beyond = lazy
        beyond.exprs[index] = Expr(code: [.slot(0), .shortCircuit(.or, 9), .slot(1)])
        XCTAssertThrowsError(try Document(data: beyond.encoded()))
        var wrongOperator = lazy
        wrongOperator.exprs[index] = Expr(code: [.slot(0), .shortCircuit(.add, 3), .slot(1)])
        XCTAssertThrowsError(try Document(data: wrongOperator.encoded()))
    }

    func testTheOldEagerFixtureRendersLikeTheNewCode() throws {
        let fixtures = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("Fixtures/format")
        let old = try Document(data: Data(contentsOf: fixtures.appendingPathComponent("format.v9.loomb")))
        XCTAssertEqual(old.exprs.map { ShortCircuitTests.shortCircuits($0.code) }.reduce(0, +), 0)
        let source = try String(contentsOf: fixtures.appendingPathComponent("format.v9.loom"), encoding: .utf8)
        let new = try LoomCompiler.compile(source)
        XCTAssertGreaterThanOrEqual(new.exprs.map { ShortCircuitTests.shortCircuits($0.code) }.reduce(0, +), 3)
        let totals: [Value] = [.int(0), .int(1), .int(2), .int(3), .int(4), .double(2.5), .null, .string("x")]
        let titles: [Value] = [.null, .string(""), .string("T"), .bool(false)]
        let names: [Value] = [.list([]), .list([.string("a")]), .list([.string("b"), .string("a")])]
        for total in totals {
            for title in titles {
                for list in names {
                    let state: [String: Value] = ["total": total, "title": title, "names": list]
                    XCTAssertEqual(texts(LoomTestPage(document: old, initialState: state).root), texts(LoomTestPage(document: new, initialState: state).root), "\(state)")
                }
            }
        }
    }
}
