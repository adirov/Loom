import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class LoopKernelTests: XCTestCase {
    func testLoopEditsAreFlushed() throws {
        let rt = try testPage("""
        state ents = map(range(40), i => ["x": i, "v": 1])
        on step(dt) { for i in range(count(ents)) { ents[i].x = ents[i].x + ents[i].v * dt } }
        on same(dt) { for i in range(count(ents)) { ents[i].v = 1 } }
        on reshape(dt) { for i in range(count(ents)) { ents[i] = ["x": i, "n": [dt]] } }
        on nest(dt) { ents = map(ents, e => ["x": e.x, "n": [dt]]) }
        VStack { Text("\\(ents[3].x)") }
        """, trust: .app)
        var flushes = 0
        rt.onNeedsFlush = { flushes += 1 }
        rt.flush()
        for n in 1...5 {
            rt.handle("step", [.int(1)])
            XCTAssertEqual(flushes, n)
            rt.flush()
        }
        rt.handle("same", [.int(0)])
        rt.handle("same", [.int(0)])
        XCTAssertEqual(flushes, 5)
        XCTAssertEqual(rt.value(of: "ents")?.asList?[3], .record(["x": .int(8), "v": .int(1)]))
        for name in ["reshape", "nest"] {
            for n in 1...18 {
                rt.handle(name, [.int(n)])
                rt.flush()
            }
            let before = flushes
            for _ in 1...2 {
                rt.handle(name, [.int(4)])
                XCTAssertEqual(flushes, before + 1, name)
                rt.flush()
            }
        }
        XCTAssertEqual(rt.value(of: "ents")?.asList?[3], .record(["x": .int(3), "n": .list([.int(4)])]))
    }

    func testLoopKeepsConditionallyAssignedLocals() throws {
        let runtime = try testPage("""
        state items = map(range(40), i => ["id": i, "pinned": i == 30, "title": "t"])
        state out = []
        on run(target) { var hit = -1; var name = nil; for m, i in items { if m.id == target { hit = i }; if m.pinned { name = m.title } }; out = [hit, name] }
        VStack { Text("loops") }
        """, trust: .app)
        runtime.handle("run", [.int(20)])
        XCTAssertEqual(runtime.value(of: "out")?.asList?.first, .int(20))
    }
}
