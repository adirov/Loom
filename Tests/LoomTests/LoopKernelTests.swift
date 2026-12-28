import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class LoopKernelTests: XCTestCase {
    final class Flushes: LoomRuntimeDelegate {
        var count = 0
        func loomRuntime(_ runtime: LoomRuntime, emitted name: String, args: [Value]) {}
        func loomRuntimeNeedsFlush(_ runtime: LoomRuntime) { count += 1 }
        func loomRuntimeWillScheduleActions(_ runtime: LoomRuntime) {}
    }

    func testLoopEditsAreFlushed() throws {
        let rt = try loomRuntime("""
        state ents = map(range(40), i => ["x": i, "v": 1])
        on step(dt) { for i in range(count(ents)) { ents[i].x = ents[i].x + ents[i].v * dt } }
        on same(dt) { for i in range(count(ents)) { ents[i].v = 1 } }
        on reshape(dt) { for i in range(count(ents)) { ents[i] = ["x": i, "n": [dt]] } }
        on nest(dt) { ents = map(ents, e => ["x": e.x, "n": [dt]]) }
        VStack { Text("\\(ents[3].x)") }
        """, trust: .app)
        let flushes = Flushes()
        rt.delegate = flushes
        _ = rt.flush()
        for n in 1...5 {
            rt.handle("step", [.int(1)])
            XCTAssertEqual(flushes.count, n)
            _ = rt.flush()
        }
        rt.handle("same", [.int(0)])
        rt.handle("same", [.int(0)])
        XCTAssertEqual(flushes.count, 5)
        XCTAssertEqual(rt.value(of: "ents")?.asList?[3], .record(["x": .int(8), "v": .int(1)]))
        for name in ["reshape", "nest"] {
            for n in 1...18 {
                rt.handle(name, [.int(n)])
                _ = rt.flush()
            }
            let before = flushes.count
            for _ in 1...2 {
                rt.handle(name, [.int(4)])
                XCTAssertEqual(flushes.count, before + 1, name)
                _ = rt.flush()
            }
        }
        XCTAssertEqual(rt.value(of: "ents")?.asList?[3], .record(["x": .int(3), "n": .list([.int(4)])]))
    }

    func testLoopKeepsConditionallyAssignedLocals() throws {
        let runtime = try loomRuntime("""
        state items = map(range(40), i => ["id": i, "pinned": i == 30, "title": "t"])
        state out = []
        on run(target) { var hit = -1; var name = nil; for m, i in items { if m.id == target { hit = i }; if m.pinned { name = m.title } }; out = [hit, name] }
        VStack { Text("loops") }
        """, trust: .app)
        runtime.handle("run", [.int(20)])
        XCTAssertEqual(runtime.value(of: "out")?.asList?.first, .int(20))
    }
}
