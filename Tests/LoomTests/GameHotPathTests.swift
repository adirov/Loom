import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class GameHotPathTests: XCTestCase {
    func render(_ source: String, trust: LoomTrust = .app) throws -> (Document, LoomRuntime) {
        let doc = try LoomCompiler.compile(source)
        let back = try Document(data: doc.encoded())
        XCTAssertEqual(back, doc)
        let rt = LoomRuntime(document: back, trust: trust)
        _ = rt.flush()
        return (back, rt)
    }

    func testSmallPureFunctionsInlineWithoutBuildingVectors() throws {
        let (doc, rt) = try render("""
        import v from "loom:vec3"
        state a = [1, 2, 3]
        VStack { Text("\\(v.dot(v.cross(a, [0, 1, 0]), [1, 1, 1]))|\\(v.add(a, v.scale(a, 2))[1])") }
        """)
        XCTAssertEqual(texts(rt.root), ["-2|6"])
        let top = doc.exprs.filter { e in e.code.contains { if case .slot = $0 { return true }; return false } }
        XCTAssertFalse(top.isEmpty)
        for e in top {
            XCTAssertFalse(e.code.contains { if case .apply = $0 { return true }; if case .makeList = $0 { return true }; return false })
        }
        rt.set("a", .list([.int(0), .int(0), .int(1)]))
        _ = rt.flush()
        XCTAssertEqual(texts(rt.root), ["-1|0"])
    }

    func testInliningKeepsRecursionAndSharedArgumentsCorrect() throws {
        let (doc, rt) = try render("""
        state n = 5
        func down(x) = x <= 0 ? 0 : down(x - 1) + 1
        func sq(x) = x * x
        func twice(x) = [x, x]
        func pick(r) = r.b
        VStack { Text("\\(down(n))|\\(sq(n + 1))|\\(twice(n * 2)[1])|\\(pick(["a": n, "b": n + 3]))") }
        """)
        XCTAssertEqual(texts(rt.root), ["5|36|10|8"])
        XCTAssertTrue(doc.exprs.contains { e in e.code.contains { if case .apply = $0 { return true }; return false } })
    }

    func testLocalAccessMatchesPlainInstructions() {
        let localAccess = Expr(code: [.local(0), .push(.int(1)), .index, .local(1), .field("x"), .binary(.add)])
        let locals: [Value] = [.list([.int(10), .int(20)]), .record(["x": .int(5)])]
        XCTAssertEqual(VM.eval(localAccess, slots: [], locals: locals, env: nil), .int(25))
        XCTAssertEqual(VM.eval(localAccess, slots: [], locals: [.string("ab"), .null], env: nil), VM.eval(Expr(code: [.push(.string("ab")), .push(.int(1)), .index, .push(.null), .field("x"), .binary(.add)]), slots: [], locals: [], env: nil))
        let targeted = Expr(code: [.local(0), .jumpIfFalse(4), .local(1), .jump(5), .push(.list([.int(7), .int(8)])), .push(.int(0)), .index])
        XCTAssertEqual(VM.eval(targeted, slots: [], locals: [.bool(true), .list([.int(1)])], env: nil), .int(1))
        XCTAssertEqual(VM.eval(targeted, slots: [], locals: [.bool(false), .null], env: nil), .int(7))
    }

    func testListItemEditsInActions() throws {
        let (_, rt) = try render("""
        state ents = [["x": 1, "v": 1], ["x": 2, "v": 2], ["x": 3, "v": 3]]
        state log = [1, 2, 3]
        on go() {
            for i in range(3) { ents[i] = ["x": ents[i].x + ents[i].v, "v": ents[i].v] }
            ents[1].x = 100
            log.append(4)
            log.remove(0)
            log[0] = 9
        }
        VStack { Text("\\(map(ents, e => e.x))|\\(log)") }
        """)
        XCTAssertTrue(rt.handle("go"))
        _ = rt.flush()
        XCTAssertEqual(texts(rt.root), ["[2, 100, 6]|[9, 3, 4]"])
    }

    func testAppDocumentsRunLargeGameSteps() throws {
        let source = """
        state ents = map(range(1500), i => ["x": i, "y": i % 7])
        state rocks = map(range(16), i => ["x": i * 50, "y": 3])
        state hits = 0
        on step() { hits = count(filter(ents, e => any(rocks, r => (e.x - r.x) * (e.x - r.x) + (e.y - r.y) * (e.y - r.y) < 25))) }
        VStack { Text("\\(hits)") }
        """
        let (_, app) = try render(source)
        XCTAssertTrue(app.handle("step"))
        _ = app.flush()
        XCTAssertEqual(texts(app.root), ["132"])
        let (_, user) = try render(source, trust: .user)
        _ = user.handle("step")
        _ = user.flush()
        XCTAssertEqual(texts(user.root), ["0"])
    }

    func testVec2AndSteeringModules() throws {
        let (_, rt) = try render("""
        import v from "loom:vec2"
        import steer from "loom:steer"
        state a = steer.agent([0, 0], [0, 0])
        state ticks = 0
        on step() {
            for i in range(240) { a = steer.integrate(steer.defaults, a, steer.arrive(steer.defaults, a, [100, 50]), 1 / 60) }
        }
        VStack {
            Text("\\(round(v.len([3, 4])))|\\(v.dot(v.perp([1, 0]), [0, 1]))|\\(v.circles([0, 0], 1, [1.5, 0], 1))|\\(v.rects([0, 0, 2, 2], [3, 0, 1, 1]))")
            Text("\\(v.dist(a.p, [100, 50]) < 3)")
        }
        """)
        XCTAssertEqual(texts(rt.root).first, "5|1|true|false")
        XCTAssertTrue(rt.handle("step"))
        _ = rt.flush()
        XCTAssertEqual(texts(rt.root).last, "true")
    }
}
