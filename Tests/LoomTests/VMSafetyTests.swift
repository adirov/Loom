import XCTest
@testable import LoomCore

final class VMSafetyTests: XCTestCase {
    private func run(_ code: [Instr], locals: [Value] = [.int(1)], program: [Expr] = []) -> Value {
        VM.eval(Expr(code: code), slots: [.int(5)], locals: locals, env: nil, program: program)
    }

    func testUnbalancedStackUnderflowYieldsNull() {
        XCTAssertEqual(run([.binary(.add)]), .null)
        XCTAssertEqual(run([.index, .index, .index]), .null)
        XCTAssertEqual(run([.call(.count, 200)]), .int(0))
        XCTAssertEqual(run([.makeList(60_000)]), .null)
        XCTAssertEqual(run([.concat(60_000)]), .null)
        if case .record = run([.makeRecord(["a", "b", "c"])]) {} else { XCTFail("record expected") }
        XCTAssertEqual(run([.host(0, 250)]), .null)
        XCTAssertEqual(run([.field("x"), .jumpIfFalse(0)]), .null)
    }

    func testOutOfRangeOperandsYieldNull() {
        XCTAssertEqual(run([.local(-1)]), .null)
        XCTAssertEqual(run([.local(Int32.min)]), .null)
        XCTAssertEqual(run([.local(Int32.max)]), .null)
        XCTAssertEqual(run([.slot(-1)]), .null)
        XCTAssertEqual(run([.slot(Int32.max)]), .null)
        XCTAssertEqual(run([.localField(-1, LoomFieldSite.make("x"))]), .null)
        XCTAssertEqual(run([.localIndex(-7, 3)]), .null)
        XCTAssertEqual(run([.push(.int(1)), .jump(-5)]), .null)
        XCTAssertEqual(run([.push(.int(1)), .jump(Int32.max)]), .null)
        XCTAssertEqual(run([.apply(-1, 3)]), .null)
        XCTAssertEqual(run([.apply(Int32.max, 0)]), .null)
        XCTAssertEqual(run([.push(.list([.int(1)])), .each(.map, -1, 0)]), .null)
    }

    func testFrameStoresStayInsideTheFrame() {
        XCTAssertEqual(run([.frame(1), .push(.int(9)), .store(200), .local(0)]), .null)
        XCTAssertEqual(run([.frame(2), .push(.int(9)), .store(1), .local(1)]), .int(9))
        let callee = Expr(code: [.frame(1), .push(.int(3)), .store(255), .push(.int(4)), .store(0), .local(0), .local(100), .binary(.add)])
        _ = run([.apply(0, 0)], program: [callee])
        let deep = Expr(code: [.apply(0, 255)])
        XCTAssertEqual(run([.apply(0, 0)], program: [deep]), .null)
    }

    func testCollectionFieldReadsRespectItemScopeAndWorkLimit() {
        let rows: [Value] = [
            .record(["count": 7]), .record(["other": 9]), .list([1, 2]),
            .string(String(repeating: "x", count: 65)), .null, .record(["a": 4, "count": 3])
        ]
        func check(_ op: EachOp, local: Int32, expected: Value, work: Int) {
            let body = Expr(code: [.local(local), .field("count")])
            var code: [Instr] = [.slot(0)]
            if op == .reduce { code.append(.push(.record(["count": 22]))) }
            code.append(.each(op, 0, 1))
            var steps = 0
            let result = VM.eval(Expr(code: code), slots: [.list(rows)], locals: [.record(["count": 11])], env: nil, program: [body], work: &steps)
            XCTAssertEqual(result, expected)
            XCTAssertEqual(steps, work)
        }
        check(.map, local: 1, expected: .list([7, .null, 2, 65, .null, 3]), work: 16)
        check(.filter, local: 1, expected: .list([rows[0], rows[2], rows[3], rows[5]]), work: 16)
        check(.find, local: 1, expected: rows[0], work: 4)
        check(.map, local: 0, expected: .list(Array(repeating: 11, count: rows.count)), work: 14)
        check(.reduce, local: 2, expected: 3, work: 17)
        check(.reduce, local: 1, expected: .null, work: 15)

        let expr = Expr(code: [.slot(0), .each(.map, 0, 0)])
        let program = [Expr(code: [.local(0), .field("id")])]
        let limit = (VM.stepLimit - 2) / 2
        let record = Value.record(["id": 5])
        for count in [limit, limit + 1] {
            var work = 0
            let items = Value.list(Array(repeating: record, count: count))
            let result = VM.eval(expr, slots: [items], locals: [], env: nil, program: program, work: &work)
            XCTAssertEqual(work, 2 + 2 * count)
            XCTAssertEqual(result.asList?.count, count == limit ? limit : nil)
        }
    }

    func testMappedFieldsChargeReturnedValuesAndKeepStableSortOrder() {
        let text = Value.string(String(repeating: "é", count: 64))
        let list = Value.list([1, 2, 3])
        let record = Value.record(["a": 1, "b": 2])
        let rows: [Value] = [
            .record(["id": 2, "value": text]), .record(["id": 1]),
            .record(["value": list, "id": 2]), .record(["id": 1, "value": record])
        ]
        func check(_ op: EachOp, _ items: [Value], _ name: String, _ expected: Value, work: Int) {
            let body = Expr(code: [.local(1), .field(name)])
            let expression = Expr(code: [.slot(0), .each(op, 0, 1)])
            var steps = 0
            let result = VM.eval(expression, slots: [.list(items)], locals: [record], env: nil, program: [body], work: &steps)
            XCTAssertEqual(result, expected)
            XCTAssertEqual(steps, work)
        }
        check(.map, [], "value", .list([]), work: 2)
        check(.map, rows, "value", .list([text, .null, list, record]), work: 19)
        check(.sortBy, rows, "id", .list([rows[1], rows[3], rows[0], rows[2]]), work: 10)
        let large = Value.record(["value": .list(Array(repeating: 0, count: 50_000))])
        check(.map, [large, large, rows[0]], "value", .null, work: 100_006)
    }

    func testCollectionFieldOperationsKeepCapturesAndPerItemCosts() {
        let text = Value.string(String(repeating: "x", count: 64))
        let rows = Value.list([.record(["id": 0]), .record(["id": 7]), .record(["id": 2]), .record(["id": text])])
        func check(_ right: Instr, _ expected: [Value], work: Int) {
            let body = Expr(code: [.local(1), .field("id"), right, .binary(.eq)])
            let expr = Expr(code: [.slot(0), .each(.map, 0, 1)])
            var steps = 0
            let value = VM.eval(expr, slots: [rows, text], locals: [7], env: nil, program: [body], work: &steps)
            XCTAssertEqual(value, .list(expected))
            XCTAssertEqual(steps, work)
        }
        check(.push(2), [false, false, true, false], work: 12)
        check(.slot(1), [false, false, false, true], work: 20)
        check(.local(0), [false, true, false, false], work: 12)
        check(.local(2), [true, false, true, false], work: 12)
        check(.local(1), [false, false, false, false], work: 12)

        let inner = Expr(code: [.local(2), .field("id"), .local(0), .binary(.eq)])
        let outer = Expr(code: [.slot(0), .each(.findIndex, 0, 2)])
        let expr = Expr(code: [.push(.list([7, 2, 4])), .each(.map, 1, 0)])
        XCTAssertEqual(VM.eval(expr, slots: [rows], locals: [], env: nil, program: [inner, outer]), .list([1, 2, -1]))
    }

    func testCollectionOperationsKeepItemIndexAndAccumulatorSeparate() {
        let text = Value.string(String(repeating: "x", count: 64))
        let items = Value.list([0, 7, 2, text])
        func check(_ op: EachOp, right: Instr, expected: Value, work: Int) {
            let expr = Expr(code: [.slot(0), .each(op, 0, 1)])
            let body = Expr(code: [.local(1), right, .binary(.eq)])
            var steps = 0
            let result = VM.eval(expr, slots: [items, text], locals: [7], env: nil, program: [body], work: &steps)
            XCTAssertEqual(result, expected)
            XCTAssertEqual(steps, work)
        }
        check(.filter, right: .local(0), expected: .list([7]), work: 12)
        check(.filter, right: .slot(1), expected: .list([text]), work: 20)
        check(.findIndex, right: .push(2), expected: 2, work: 8)
        check(.filter, right: .local(2), expected: .list([0, 2]), work: 12)
        check(.count, right: .local(1), expected: 4, work: 14)

        let reduce = Expr(code: [.push(.list([3, 5, 7])), .push(11), .each(.reduce, 0, 1)])
        let captured = Expr(code: [.local(2), .local(0), .binary(.sub)])
        let accumulated = Expr(code: [.local(2), .local(1), .binary(.sub)])
        XCTAssertEqual(VM.eval(reduce, slots: [], locals: [2], env: nil, program: [captured]), 5)
        XCTAssertEqual(VM.eval(reduce, slots: [], locals: [2], env: nil, program: [accumulated]), -6)
    }

    func testStackLimitAndRecursionStayBounded() {
        let pushes = [Instr](repeating: .push(.int(1)), count: VM.stackLimit + 10)
        XCTAssertEqual(run(pushes), .null)
        let loop = Expr(code: [.apply(0, 0), .apply(0, 0)])
        _ = run([.apply(0, 0)], program: [loop])
        XCTAssertEqual(run([.jump(0)]), .null)
    }

    func testRandomBytecodeNeverEscapesTheStack() {
        var rng = SystemRandomNumberGenerator()
        let sites = [LoomFieldSite.make("a"), LoomFieldSite.make("b")]
        func instr() -> Instr {
            let n = Int32.random(in: -4...8, using: &rng)
            switch Int.random(in: 0..<21, using: &rng) {
            case 19: return .shortCircuit([BinaryOp.and, .or, .coalesce, .add].randomElement(using: &rng) ?? .and, n)
            case 0: return .push(.int(Int(n)))
            case 1: return .slot(n)
            case 2: return .local(n)
            case 3: return .field(sites[Int.random(in: 0..<2, using: &rng)])
            case 4: return .index
            case 5: return .unary(.neg)
            case 6: return .binary(.add)
            case 7: return .jump(n)
            case 8: return .jumpIfFalse(n)
            case 9: return .call(.count, UInt8.random(in: 0...255, using: &rng))
            case 10: return .concat(UInt16.random(in: 0...300, using: &rng))
            case 11: return .makeList(UInt16.random(in: 0...300, using: &rng))
            case 12: return .makeRecord(["a", "b"])
            case 13: return .host(n, UInt8.random(in: 0...255, using: &rng))
            case 14: return .apply(n, UInt8.random(in: 0...255, using: &rng))
            case 15: return .each(.map, n, UInt8.random(in: 0...255, using: &rng))
            case 16: return .frame(UInt8.random(in: 0...255, using: &rng))
            case 17: return .store(UInt8.random(in: 0...255, using: &rng))
            case 18: return .localField(n, sites[0])
            default: return .localIndex(n, n)
            }
        }
        for _ in 0..<400 {
            let program = (0..<3).map { _ in Expr(code: (0..<Int.random(in: 0...12, using: &rng)).map { _ in instr() }) }
            let code = (0..<Int.random(in: 1...16, using: &rng)).map { _ in instr() }
            _ = run(code, locals: [.int(1), .record(["a": .int(2)]), .list([.int(3)])], program: program)
            _ = VM.eval(Expr(code: code), slots: [], locals: [], env: nil, program: program)
        }
    }
}
