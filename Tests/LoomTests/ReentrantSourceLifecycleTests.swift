import XCTest
@testable import LoomCompiler
@_spi(LoomTools) @testable import LoomCore

final class ReentrantSourceLifecycleTests: XCTestCase {
    private func makeRuntime(_ subscribe: @escaping ([Value], LoomCall, @escaping (Value) -> Void) -> () -> Void) throws -> LoomRustSession {
        let libraries = feedLibrary("watch", "query")
        libraries.implementSource("feed.watch", subscribe)
        return try loomRuntime("""
        import feed
        state query = "drafts"
        state first = "" from feed.watch(query)
        state second = "" from feed.watch("starred")
        Text(first + second)
        """, libraries: libraries)
    }

    func testPublishOnTheMainThreadReachesTheReplacementRuntime() throws {
        let document = try LoomCompiler.compile("""
        state status = "old"
        Text(status)
        """)
        let retired = LoomRustSession(document: document)
        let current = LoomRustSession(document: document)
        retired.replacement = current
        retired.publish("status", .string("new"))
        XCTAssertEqual(current.value(of: "status"), .string("new"))
    }

    func testDisconnectedSourceReportsCurrentArguments() throws {
        let runtime = try makeRuntime { _, _, _ in {} }
        runtime.libraries = nil
        runtime.activateSources()
        runtime.set("query", .string("published"))
        _ = runtime.flush()
        let source = try XCTUnwrap(runtime.developerSources().first)
        XCTAssertFalse(source.connected)
        XCTAssertEqual(source.arguments, [.string("published")])
    }

    func testSuspendingDuringActivationSkipsRemainingSubscriptions() throws {
        var starts: [Value] = []
        var cancels: [Value] = []
        var suspendOnStart = true
        weak var runtime: LoomRustSession?
        let instance = try makeRuntime { args, _, emit in
            let query = args[0]
            starts.append(query)
            if suspendOnStart { runtime?.suspendSources() }
            else { emit(query) }
            return { cancels.append(query) }
        }
        runtime = instance
        instance.activateSources()
        XCTAssertEqual(starts, [.string("drafts")])
        XCTAssertEqual(cancels, [.string("drafts")])
        XCTAssertEqual(instance.activeSubscriptions, 0)

        suspendOnStart = false
        instance.activateSources()
        XCTAssertEqual(starts, [.string("drafts"), .string("drafts"), .string("starred")])
        XCTAssertEqual(instance.activeSubscriptions, 2)
        XCTAssertEqual(instance.value(of: "second"), .string("starred"))
    }

    func testSuspendingDuringCancellationSkipsTheReplacementSource() throws {
        var starts: [Value] = []
        var cancels: [Value] = []
        weak var runtime: LoomRustSession?
        let instance = try makeRuntime { args, _, emit in
            let query = args[0]
            starts.append(query)
            emit(query)
            return {
                cancels.append(query)
                if query == .string("drafts") { runtime?.suspendSources() }
            }
        }
        runtime = instance
        instance.activateSources()
        instance.set("query", .string("published"))
        _ = instance.flush()
        XCTAssertEqual(starts, [.string("drafts"), .string("starred")])
        XCTAssertEqual(cancels, [.string("drafts"), .string("starred")])
        XCTAssertEqual(instance.activeSubscriptions, 0)

        instance.activateSources()
        XCTAssertEqual(instance.activeSubscriptions, 2)
        XCTAssertEqual(instance.value(of: "first"), .string("published"))
        let next = LoomRustSession(document: instance.document)
        instance.replacement = next
        XCTAssertEqual(instance.activeSubscriptions, 0)
        XCTAssertEqual(cancels, ["drafts", "starred", "published", "starred"])
    }

    func testReactivatingInsideAnOlderSubscriptionKeepsOnlyTheNewCallbacks() throws {
        var starts: [Value] = []
        var cancels: [Int] = []
        weak var runtime: LoomRustSession?
        let instance = try makeRuntime { args, _, emit in
            let query = args[0]
            let id = starts.count
            starts.append(query)
            if id == 0 {
                runtime?.suspendSources()
                runtime?.activateSources()
            } else {
                emit(query)
            }
            return { cancels.append(id) }
        }
        runtime = instance
        instance.activateSources()
        XCTAssertEqual(starts, [.string("drafts"), .string("drafts"), .string("starred")])
        XCTAssertEqual(cancels, [0])
        XCTAssertEqual(instance.activeSubscriptions, 2)

        instance.suspendSources()
        XCTAssertEqual(cancels.sorted(), [0, 1, 2])
        XCTAssertEqual(instance.activeSubscriptions, 0)
    }

    func testASourceFollowsAnotherSourceWhenEverythingChangedBeforeTheUpdate() throws {
        let libraries = feedLibrary("double", "value")
        var publish: [Value: (Value) -> Void] = [:]
        libraries.implementSource("feed.double") { args, _, emit in
            publish[args[0]] = emit
            emit(.int((args[0].asInt ?? 0) * 2))
            return {}
        }
        let runtime = try loomRuntime("""
        import feed
        state page = 1
        state details = 0 from feed.double(summary)
        state summary = 0 from feed.double(page)
        Text(str(details))
        """, libraries: libraries)
        runtime.activateSources()
        _ = runtime.flush()
        XCTAssertEqual(runtime.value(of: "details"), .int(4))
        try XCTUnwrap(publish[.int(2)])(.int(100))
        try XCTUnwrap(publish[.int(1)])(.int(7))
        runtime.set("page", .int(5))
        _ = runtime.flush()
        XCTAssertEqual(runtime.value(of: "summary"), .int(10))
        XCTAssertEqual(runtime.value(of: "details"), .int(20))
        XCTAssertFalse(runtime.hasPendingChanges)
    }
}
