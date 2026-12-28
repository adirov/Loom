import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class KernelTests: XCTestCase {
    static let source = """
    import v from "loom:vec3"
    state ents = map(range(20), i => ["x": i % 4 * 2.5, "y": i, "vx": i % 3 - 1, "name": "e" + str(i), "p": [i, i * 0.5, 1]])
    state rocks = map(range(5), i => ["x": i * 3, "y": i % 2])
    state mixed = [1, 2.5, "s", nil, true, [1, 2], ["k": 1], -0.0]
    state tags = ["a": 1, "b": 2]
    state out = 0
    func sq(x) = x * x
    func hyp(a, b) {
        let s = sq(a) + sq(b)
        return sqrt(s)
    }
    func fact(n) = n <= 1 ? 1 : n * fact(n - 1)
    func pick(e) = e.x > 3 ? [e.x, e.y] : [0, e.y]
    func rec(e) = ["a": e.x + 1, "b": e.y, "a": 7]
    func shaped(e, k) {
        let q = k > 1 ? ["u": e.x, "w": k] : ["u": 0, "w": e.y]
        return q.u * 2 + q.w
    }
    on t1(a, b) { out = map(range(10), i => v.dot(v.norm(v.cross([i, a, 2], [b, i, 1])), v.add(v.scale([1, 2, 3], a), [i, 0, 1]))) }
    on t2(a, b) { out = map(ents, e => ["x": e.x + e.vx * a * 60, "y": e.y + b, "vx": e.vx]) }
    on t3(a, b) { out = map(ents, e => any(rocks, r => (e.x - r.x) * (e.x - r.x) + (e.y - r.y) * (e.y - r.y) < b)) }
    on t4(a, b) { out = [filter(ents, e => e.x > a), count(ents, e => e.vx == 0), first(ents, e => e.y == b), findIndex(ents, e => e.y > a)] }
    on t5(a, b) { out = [sum(ents, e => e.x), reduce(ents, 0, (s, e) => s + e.y * a), minBy(ents, e => e.x - a), maxBy(rocks, r => r.y), all(ents, e => e.y >= b)] }
    on t6(a, b) { out = [map(ents, e => e.name + str(a)), map(ents, e => e.p[0] + e.p[2] * a), map(ents, e => pick(e)), map(ents, e => rec(e).a + rec(e).b)] }
    on t7(a, b) { out = [map(range(a, b), i => fact(i)), map(range(b), i => hyp(i, a)), map(range(4), i => shaped(ents[i], a))] }
    on t8(a, b) { out = [map(mixed, m => m + a), map(mixed, m => m == a || m == "s"), map(mixed, m => m * b), map(mixed, m => -m), map(mixed, m => !m)] }
    on t9(a, b) { out = [map(ents, e => e.missing ?? a), sum(map(range(6), i => i / 2)), map(range(5), i => i % b), map(range(5), i => -i * a / (i - 2))] }
    on t10(a, b) { out = [map(range(4), i => [i, -i][i % 2]), map(ents, e => e.x > 2 && e.y < 10 ? "big" : "small"), map(range(3), i => map(range(3), j => i * j + a))] }
    on t11(a, b) { out = [count(ents, e => any(rocks, r => r.x == e.y)), map(range(3), i => min(i, a) + max(i, b) + abs(i - a) + floor(a / 3) + round(b * 1.5) + pow(i, 2) + atan2(i, b) + ceil(a))] }
    on t12(a, b) { out = [map(range(3), i => ["k": i, "a": a]).count, ents[0].x + ents[1].p[1], map(range(a), i => i < b ? i : b), map(ents, e => e.x >= a ? e.x <= b : e.x != b)] }
    on t13(a, b) { out = [map(range(3), i => sqrt(i - 1) ?? -1), map(range(3), i => sin(i * a) + cos(b) + tan(i)), map(tags, t => t.key + str(t.value)), map(range(3), i => i == 1 ? a : nil)] }
    on t14(a, b) { out = [reduce(range(5), [0, 0], (s, i) => [s[0] + i, s[1] + a]), reduce(range(5), a, (s, i) => s * 2 + i), map(range(a), i => [i, i * 2]).count] }
    on t15(a, b) { out = [map(ents, e => e.p), map(ents, e => [e.x, e.y]), map(range(3), i => ["v": [i, a], "w": b]), map(range(2), i => "\\(i):\\(a)")] }
    on t16(a, b) { out = [sum(range(a)), count(range(b)), map(range(3), i => i + 9223372036854775806), map(range(3), i => (i - 1) * -9223372036854775807)] }
    VStack { Text("kernel") }
    """

    static let arguments: [[Value]] = [
        [.int(2), .int(3)],
        [.double(0.5), .double(-1.25)],
        [.int(Int.max), .int(2)],
        [.null, .bool(true)],
        [.string("4"), .int(0)],
        [.double(.nan), .int(1)],
        [.list([.int(1)]), .record(["k": .int(1)])],
        [.int(-3), .double(7.5)],
        [.double(1.0 / 60), .int(400)],
    ]

    func testMinAndMaxSkipNilInEitherPosition() throws {
        let rt = try loomRuntime("""
        state out = [min(nil, 2), min(2, nil), max(nil, 2), min([nil, 3, 2]), max([nil, 2, 3])]
        VStack { Text("x") }
        """, trust: .app)
        _ = rt.flush()
        XCTAssertEqual(rt.value(of: "out"), .list([.int(2), .int(2), .int(2), .int(2), .int(3)]))
    }

    func testContainsHandlesChangingKeysWithinFilter() throws {
        let predicate = Expr(code: [.local(0), .push(.int(7)), .call(.contains, 2)])
        let filter = Expr(code: [.slot(0), .each(.filter, 0, 0)])
        let program = [predicate, filter]
        let keys = [Value](repeating: .int(4), count: 31)
        let hit = Value.list(keys + [.double(7)])
        let miss = Value.list(keys + [.int(8)])
        let rows = [Value](repeating: hit, count: 32) + [miss, hit, miss]
        let slots: [Value] = [.list(rows)]
        let expected = Value.list([Value](repeating: hit, count: 33))
        var work = 0
        XCTAssertEqual(VM.eval(filter, slots: slots, locals: [], env: nil, program: program, work: &work), expected)
    }

    func testRecursiveResultDoesNotChangeWhenTheExpressionGetsHot() throws {
        let rt = try loomRuntime("""
        state out = nil
        func sumTo(n) = n <= 0 ? 0 : n + sumTo(n - 1)
        on total(n) { out = map([n], x => sumTo(x)) }
        VStack { Text("depth") }
        """, trust: .app)
        _ = rt.flush()
        for round in 0..<20 {
            rt.handle("total", [.int(0)])
            rt.handle("total", [.int(31)])
            XCTAssertEqual(rt.value(of: "out"), .list([.int(496)]), "round \(round)")
        }
    }

    func testRuntimeKeepsValuesForHotHandlers() throws {
        let rt = try loomRuntime("""
        state ents = map(range(50), i => ["x": i, "v": i % 3])
        state total = 0
        on frame(dt) {
            ents = map(ents, e => ["x": e.x + e.v * dt, "v": e.v])
            total = sum(ents, e => e.x)
        }
        VStack { Text("\\(total)") }
        """, trust: .app)
        _ = rt.flush()
        for _ in 0..<40 { rt.handle("frame", [.double(0.5)]) }
        let ents = try XCTUnwrap(rt.value(of: "ents")?.asList)
        XCTAssertEqual(ents[4], .record(["x": .double(4 + 40 * 0.5), "v": .int(1)]))
        XCTAssertEqual(ents[3], .record(["x": .double(3), "v": .int(0)]))
        let expected = (0..<50).reduce(0.0) { (total: Double, index: Int) -> Double in
            total + Double(index) + Double(index % 3) * 20
        }
        XCTAssertEqual(rt.value(of: "total")?.asDouble, expected)
    }

    func testAccumulatedListStaysOverTheStepLimitWhenTheExpressionGetsHot() throws {
        let rt = try loomRuntime("""
        state n = 0
        state out = 0
        on collect(n) { out = reduce(range(n), [], (list, i) => list + [i]) }
        VStack { Text("steps") }
        """, trust: .user)
        _ = rt.flush()
        func overTheLimit(_ step: String) {
            rt.handle("collect", [.int(600)])
            XCTAssertEqual(rt.value(of: "out"), .list([.int(0)]), step)
            XCTAssertEqual(rt.lastActionError, "expression instruction limit", step)
        }
        rt.handle("collect", [.int(1)])
        overTheLimit("cold")
        for _ in 0..<20 { rt.handle("collect", [.int(1)]) }
        overTheLimit("hot")
    }
}
