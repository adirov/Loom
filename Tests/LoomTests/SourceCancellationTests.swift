import XCTest
@testable import LoomCompiler
@testable import LoomCore

func feedLibrary(_ name: String, _ argument: String) -> LoomLibraries {
    LoomLibraries([LoomLibrary(name: "feed", summary: "", functions: [LoomFunction(name, [argument], kind: .source, summary: "")])])
}

final class SourceCancellationTests: XCTestCase {
    func testRetiredSourceCannotPublishOrSendToTheDocument() throws {
        let libraries = feedLibrary("watch", "query")
        var emitters: [(Value) -> Void] = []
        var calls: [LoomCall] = []
        libraries.implementSource("feed.watch") { args, call, emit in
            emitters.append(emit)
            calls.append(call)
            emit(args[0])
            return { emit(.string("cancelled")) }
        }
        let runtime = try loomRuntime("""
        import feed
        state query = "drafts"
        state selected = "" from feed.watch(query)
        state event = ""
        on notice(text) { event = text }
        Text(selected)
        """, libraries: libraries)
        runtime.activateSources()
        XCTAssertEqual(runtime.value(of: "selected"), .string("drafts"))
        XCTAssertEqual(emitters.count, 1)

        let previous = try XCTUnwrap(emitters.first)
        let previousCall = try XCTUnwrap(calls.first)
        previousCall.send("notice", [.string("queued by drafts")])
        runtime.set("query", .string("published"))
        _ = runtime.flush()
        XCTAssertEqual(emitters.count, 2)
        XCTAssertEqual(runtime.value(of: "selected"), .string("published"))
        previous(.string("stale drafts"))
        XCTAssertEqual(runtime.value(of: "selected"), .string("published"))

        awaitMain()
        XCTAssertEqual(runtime.value(of: "event"), .string(""))

        let current = try XCTUnwrap(emitters.last)
        current(.string("new entry"))
        XCTAssertEqual(runtime.value(of: "selected"), .string("new entry"))
        runtime.suspendSources()
        XCTAssertEqual(runtime.activeSubscriptions, 0)
        XCTAssertEqual(runtime.value(of: "selected"), .string("new entry"))
        current(.string("stale published"))
        XCTAssertEqual(runtime.value(of: "selected"), .string("new entry"))
    }

    func testAValueDroppedWithItsSourceStillArrivesFromTheNextOne() throws {
        let saved = (LoomListOps.enabled, LoomListOps.offMain)
        defer { (LoomListOps.enabled, LoomListOps.offMain) = saved }
        (LoomListOps.enabled, LoomListOps.offMain) = (true, true)
        let libraries = feedLibrary("watch", "query")
        var emitters: [(Value) -> Void] = []
        libraries.implementSource("feed.watch") { _, _, emit in
            emitters.append(emit)
            return {}
        }
        let runtime = try loomRuntime("""
        import feed
        state query = "a"
        state rows = [] from feed.watch(query)
        ScrollView { List { for row in rows key row.id { Text(row.title).frame(height: 20) } } }
        """, libraries: libraries, trust: .app)
        runtime.activateSources()
        _ = runtime.flush()
        let rows = Value.list([.record(["id": .int(1), "title": .string("One")])])
        func publishInBackground(_ emit: @escaping (Value) -> Void) {
            let done = DispatchSemaphore(value: 0)
            DispatchQueue.global().async {
                emit(rows)
                done.signal()
            }
            done.wait()
        }

        publishInBackground(try XCTUnwrap(emitters.last))
        runtime.set("query", .string("b"))
        _ = runtime.flush()
        XCTAssertEqual(emitters.count, 2)
        publishInBackground(try XCTUnwrap(emitters.first))
        publishInBackground(try XCTUnwrap(emitters.last))

        awaitMain()
        XCTAssertEqual(runtime.value(of: "rows"), rows)
    }
}
