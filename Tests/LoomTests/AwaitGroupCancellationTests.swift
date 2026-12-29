import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class AwaitGroupCancellationTests: XCTestCase {
    func testCancellingInsideFirstHostCallStopsLaterGroupBranches() throws {
        for group in ["all", "race"] {
            let api = LoomLibrary(name: "api", summary: "", functions: [
                LoomFunction("fetch", ["id"], kind: .async, access: .public, summary: "")
            ])
            let libraries = LoomLibraries([api])
            var started: [Value] = []
            var cancelled: [Value] = []
            var shouldCancel = true
            weak var runtime: LoomTestPage?
            libraries.implementAsync("api.fetch") { args, call in
                let id = args[0]
                started.append(id)
                call.onCancel { cancelled.append(id) }
                if shouldCancel && id == .int(1) { runtime?.cancelPendingAwaits() }
                call.reply(id)
            }
            let instance = try testPage("""
            import api
            state result = nil
            on load { result = await \(group)(api.fetch(1), api.fetch(2)) }
            Text("")
            """, libraries: libraries)
            runtime = instance

            XCTAssertTrue(instance.handle("load"))
            XCTAssertEqual(started, [.int(1)], group)
            XCTAssertEqual(cancelled, [.int(1)], group)
            XCTAssertEqual(instance.pendingAwaitCount, 0, group)
            XCTAssertEqual(instance.value(of: "result"), .null, group)

            shouldCancel = false
            started.removeAll()
            cancelled.removeAll()
            XCTAssertTrue(instance.handle("load"))
            XCTAssertEqual(started, [.int(1), .int(2)], group)
            let resumed = expectation(description: group)
            DispatchQueue.main.async {
                DispatchQueue.main.async { resumed.fulfill() }
            }
            wait(for: [resumed], timeout: 1)
            XCTAssertEqual(instance.pendingAwaitCount, 0, group)
            XCTAssertEqual(instance.value(of: "result"), group == "all" ? .list([.int(1), .int(2)]) : .int(1), group)
        }
    }
}
