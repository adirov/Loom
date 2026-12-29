import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class ValueChangeTests: XCTestCase {
    private func runtime(_ source: String) throws -> LoomRustSession {
        let rt = try loomRuntime(source, trust: .app, encoded: true)
        _ = rt.flush()
        return rt
    }

    private func set(_ rt: LoomRustSession, _ name: String, _ value: Value) {
        rt.set(name, value)
        _ = rt.flush()
    }

    func testRunsOnceAfterTheUpdateInWhichTheValueChangedWithOldAndNewValues() throws {
        let rt = try runtime("""
        state a = 0
        state other = 0
        state runs = 0
        state seen = []
        Text("x").onChange(of: a * 2) { runs += 1; seen.append([oldValue, newValue]) }
        """)
        XCTAssertEqual(rt.value(of: "runs"), .int(0))
        set(rt, "other", .int(3))
        XCTAssertEqual(rt.value(of: "runs"), .int(0))
        set(rt, "a", .int(1))
        XCTAssertEqual(rt.value(of: "runs"), .int(1))
        XCTAssertEqual(rt.value(of: "seen"), .list([.list([.int(0), .int(2)])]))
        set(rt, "a", .int(1))
        XCTAssertEqual(rt.value(of: "runs"), .int(1))
        set(rt, "a", .int(4))
        XCTAssertEqual(rt.value(of: "seen"), .list([.list([.int(0), .int(2)]), .list([.int(2), .int(8)])]))
    }

    func testEachWatcherOnOneViewRunsItsOwnBlock() throws {
        let rt = try runtime("""
        state a = 0
        state b = 0
        state log = []
        Text("x").onChange(of: a) { log.append("a") }.onChange(of: b) { log.append("b") }
        """)
        set(rt, "b", .int(1))
        XCTAssertEqual(rt.value(of: "log"), .list([.string("b")]))
        set(rt, "a", .int(1))
        XCTAssertEqual(rt.value(of: "log"), .list([.string("b"), .string("a")]))
    }

    func testWritesOfTheBlockShowInTheSameFlushAndASelfFeedingWatcherStops() throws {
        let rt = try runtime("""
        state a = 0
        state tick = 5
        state n = 0
        Text("\\(tick)").onChange(of: a) { tick = 0 }.id("t")
        Text("loop").onChange(of: n) { n += 1 }
        """)
        set(rt, "a", .int(1))
        XCTAssertEqual(rt.value(of: "tick"), .int(0))
        XCTAssertEqual(rt.root.children.first?.style.text, "0")
        XCTAssertFalse(rt.hasPendingChanges)
        set(rt, "n", .int(1))
        XCTAssertGreaterThan(rt.value(of: "n")?.asInt ?? 0, 1)
        XCTAssertLessThan(rt.value(of: "n")?.asInt ?? 0, 20)
    }

    func testAViewCreatedLaterDoesNotRunOnItsFirstValue() throws {
        let rt = try runtime("""
        state show = false
        state a = 1
        state runs = 0
        VStack { if show { Text("x").onChange(of: a) { runs += 1 } } }
        """)
        set(rt, "show", .bool(true))
        XCTAssertEqual(rt.value(of: "runs"), .int(0))
        set(rt, "a", .int(2))
        XCTAssertEqual(rt.value(of: "runs"), .int(1))
    }

    func testTheBlockIsNotATapAndTheModifierNeedsAnAction() throws {
        let rt = try runtime("""
        state a = 0
        Text("x").onChange(of: a) { a = 0 }
        """)
        XCTAssertNil(rt.root.children.first?.style.onTap)
        XCTAssertThrowsError(try LoomCompiler.compile("state a = 0\nText(\"x\").onChange(of: a)"))
    }

    func testAConstantWatcherBeforeAnotherDoesNotShiftTheBlocks() throws {
        let rt = try runtime("""
        state b = 0
        state log = []
        component Watched(key) { Text("x").onChange(of: key) { log.append("inner") }.onChange(of: b) { log.append("b") } }
        VStack {
            Text("x").onChange(of: 1) { log.append("one") }.onChange(of: b) { log.append("b") }
            Watched(key: "fixed")
        }
        """)
        set(rt, "b", .int(1))
        XCTAssertEqual(rt.value(of: "log"), .list([.string("b"), .string("b")]))
    }

    func testAWatcherInALazyRowFollowsItsItem() throws {
        let rt = try runtime("""
        state items = [["id": 1, "n": 0], ["id": 2, "n": 0]]
        state log = []
        List { for item in items key item.id { Text(str(item.n)).frame(height: 20).onChange(of: item.n) { log.append([item.id, oldValue, newValue]) } } }
        """)
        func rows(_ a: Int, _ b: Int) -> Value { .list([.record(["id": .int(1), "n": .int(a)]), .record(["id": .int(2), "n": .int(b)])]) }
        let list = try XCTUnwrap(rt.lazyForEaches.first)
        for i in 0 ..< 2 { XCTAssertNotNil(rt.realize(list, row: i)) }
        _ = rt.flush()
        set(rt, "items", rows(0, 5))
        XCTAssertEqual(rt.value(of: "log"), .list([.list([.int(2), .int(0), .int(5)])]))
        set(rt, "items", rows(0, 5))
        XCTAssertEqual(rt.value(of: "log")?.asList?.count, 1)
    }

    private func member(_ id: Int, user: Int) -> Value { .record(["id": .int(id), "user": .int(user)]) }

    func testAWatcherOfARowThatIsRemovedInTheSameUpdateDoesNotRun() throws {
        let rt = try runtime("""
        state selected = 1
        state members = [["id": 1, "user": 1], ["id": 2, "user": 2]]
        state log = []
        VStack {
            for member in members key member.id {
                HStack { Text("\\(member.user)") }.onChange(of: selected == member.id) { log.append([member.id, newValue]) }
            }
        }
        """)
        rt.set("members", .list([member(2, user: 2)]))
        rt.set("selected", .int(2))
        _ = rt.flush()
        XCTAssertEqual(rt.value(of: "log"), .list([.list([.int(2), .bool(true)])]))
    }

    func testAComparisonWhoseSidesChangeTogetherDoesNotRun() throws {
        let rt = try runtime("""
        state selected = 1
        state members = [["id": 1, "user": 1], ["id": 2, "user": 2]]
        state log = []
        VStack {
            for member in members key member.id {
                Text("\\(member.user)").onChange(of: selected == member.user) { log.append([member.id, newValue]) }
            }
        }
        """)
        rt.set("members", .list([member(1, user: 5), member(2, user: 2)]))
        rt.set("selected", .int(5))
        _ = rt.flush()
        XCTAssertEqual(rt.value(of: "log"), .list([]))
        set(rt, "selected", .int(2))
        XCTAssertEqual(rt.value(of: "log"), .list([.list([.int(1), .bool(false)]), .list([.int(2), .bool(true)])]))
    }

    func testViewsBehindASelectionRunOnlyWhileTheyAreShown() throws {
        let rt = try runtime("""
        state selected = 1
        state members = [["id": 1, "user": 1], ["id": 2, "user": 2]]
        state log = []
        VStack {
            for member in members key member.id {
                if selected == member.id {
                    HStack { Text("\\(member.user)").onChange(of: member.user) { log.append(["user", member.id]) } }
                    HStack { Text("detail").onChange(of: selected) { log.append(["selected", member.id]) } }
                }
            }
        }
        """)
        rt.set("members", .list([member(1, user: 1), member(2, user: 7)]))
        rt.set("selected", .int(2))
        _ = rt.flush()
        XCTAssertEqual(rt.value(of: "log"), .list([]))
        set(rt, "members", .list([member(1, user: 1), member(2, user: 8)]))
        XCTAssertEqual(rt.value(of: "log"), .list([.list([.string("user"), .int(2)])]))
    }

    func testWatchersOfASelectionRunInDocumentOrder() throws {
        let rt = try runtime("""
        state selected = 1
        state other = 1
        state log = []
        VStack {
            for row in [1, 2] key row {
                Text("a").onChange(of: selected == row) { log.append("a" + row) }
                Text("b").onChange(of: selected == row) { log.append("b" + row) }
                Text("c").onChange(of: selected == row) { log.append("c" + row) }
                Text("d").onChange(of: other == row) { log.append("d" + row) }
                Text("e").onChange(of: other == row) { log.append("e" + row) }
            }
        }
        """)
        rt.set("other", .int(2))
        rt.set("selected", .int(2))
        _ = rt.flush()
        XCTAssertEqual(rt.value(of: "log"), .list(["a1", "b1", "c1", "a2", "b2", "c2", "d1", "e1", "d2", "e2"].map(Value.string)))
    }

    func testAValueThatChangesWithTheEnvironmentAsksForAnUpdate() throws {
        final class Delegate: LoomRuntimeDelegate {
            var flushes = 0
            func loomRuntimeNeedsFlush(_ runtime: LoomRustSession) { flushes += 1 }
            func loomRuntime(_ runtime: LoomRustSession, emitted name: String, args: [Value]) {}
            func loomRuntimeWillScheduleActions(_ runtime: LoomRustSession) {}
        }
        let doc = try LoomCompiler.compile("state runs = 0\nText(\"x\").onChange(of: l10n(\"Key\")) { runs += 1 }")
        let strings = DefaultEnvironment(strings: ["Key": "one"])
        let rt = LoomRustSession(document: doc, environment: strings, trust: .app)
        _ = rt.flush()
        let delegate = Delegate()
        rt.delegate = delegate
        strings.strings["Key"] = "two"
        rt.refreshEnvironment()
        XCTAssertGreaterThan(delegate.flushes, 0)
        _ = rt.flush()
        XCTAssertEqual(rt.value(of: "runs"), .int(1))
    }

    func testRowsThatAppearInAnUpdateDoNotRunTheirBlocks() throws {
        let rt = try runtime("""
        state messages = [["id": "a", "status": "sent"]]
        state newest = 0
        state log = []
        VStack {
            for message, index in messages key message.id {
                Text(message.status)
                    .onChange(of: message.status) { log.append([message.id, oldValue, newValue]) }
                    .onChange(of: index) { log.append([message.id, oldValue, newValue]) }
                    .onChange(of: index == newest) { log.append([message.id, newValue]) }
            }
        }
        """)
        func message(_ id: String) -> Value { .record(["id": .string(id), "status": .string("sending")]) }
        func log(after ops: [LoomListOp]) -> String? {
            XCTAssertTrue(rt.applyListOps("messages", ops))
            _ = rt.flush()
            return rt.value(of: "log")?.text
        }
        let sent: [String: Value] = ["status": .string("sent")]
        XCTAssertEqual(log(after: [.insert(at: 1, record: message("b")), .patch(key: .string("b"), fields: sent)]), "[]")
        XCTAssertEqual(log(after: [.insert(at: 2, record: message("c")), .remove(key: .string("a"))]), "[[b, 1, 0], [b, true]]")
        XCTAssertEqual(log(after: [.patch(key: .string("c"), fields: sent)]), "[[b, 1, 0], [b, true], [c, sending, sent]]")
    }
}
