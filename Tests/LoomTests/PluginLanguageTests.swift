import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class PluginLanguageTests: XCTestCase {
    private func compile(_ source: String, libraries: LoomLibraries = .standard) throws -> Document {
        try Document(data: LoomCompiler.compile(source, libraries: libraries, trust: .user).encoded())
    }

    private func wait(until condition: () -> Bool) {
        let end = Date().addingTimeInterval(1)
        while !condition(), Date() < end { RunLoop.main.run(until: Date().addingTimeInterval(0.005)) }
        XCTAssertTrue(condition())
    }

    func testTypedJSONDateOptionalAccessAndFormatVersion() throws {
        let doc = try compile(#"""
        type Ticket { title: string, time: string, notes: string? }
        state input = "{\"title\":\"A\",\"time\":\"2026-03-08T12:00:00Z\"}"
        state title = ""
        state range = []
        state encoded = ""
        on load() {
            let ticket = jsonDecode(input, Ticket)
            title = ticket?.title ?? "invalid"
            range = dateDayRange(dateParse(ticket?.time), "America/New_York") ?? []
            encoded = jsonEncode(ticket) ?? ""
        }
        Text(title)
        """#)
        XCTAssertEqual(Array(doc.encoded()[4..<6]), [8, 0])
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: doc, trust: .user))
        runtime.handle("load")
        XCTAssertEqual(runtime.value(of: "title"), .string("A"))
        let range = try XCTUnwrap(runtime.value(of: "range")?.asList)
        XCTAssertEqual(range.count, 2)
        let seconds = range.compactMap(LoomDate.instant).map(\.timeIntervalSince1970)
        XCTAssertEqual(seconds.count, 2)
        if seconds.count == 2 { XCTAssertEqual(seconds[1] - seconds[0], 23 * 3600) }
        XCTAssertNotNil(runtime.value(of: "encoded")?.asString?.range(of: "\"title\":\"A\""))
        runtime.set("input", .string(#"{"title": false, "time": ""}"#))
        runtime.handle("load")
        XCTAssertEqual(runtime.value(of: "title"), .string("invalid"))
        XCTAssertTrue(LoomDate.parse("2025-02-29T00:00:00Z").isNull)
        XCTAssertNil(LoomJSON.parse(String(repeating: "[", count: 25) + "0" + String(repeating: "]", count: 25)))
        XCTAssertNil(LoomJSON.encode(.double(.infinity)))
    }

    func testClosureCallsShadowFunctionsDuringIndexFolding() throws {
        let library = LoomLibrary(name: "probe", summary: "Test", functions: [
            LoomFunction("identity", ["value"], kind: .pure, access: .public, summary: "Identity")
        ])
        let libraries = LoomLibraries([library])
        libraries.implement("probe.identity") { $0.first ?? .null }
        let source = #"""
        import probe
        state count = 4
        func badge(n) = [n + 100]
        func décorer(n, badge: fn) = badge(n)[0]
        Text("\(décorer(count, x => [probe.identity(x * 2)])) \(badge(count)[0])")
        """#
        let document = try LoomCompiler.compile(source, libraries: libraries)
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: Document(data: document.encoded()), libraries: libraries, trust: .app))
        XCTAssertEqual(runtime.root.style.text, "8 104")
        runtime.set("count", .int(7))
        _ = runtime.flush()
        XCTAssertEqual(runtime.root.style.text, "14 107")
        XCTAssertThrowsError(try compile("""
        func apply(callback: fn) = callback(1, 2)
        Text(apply(x => x))
        """)) { error in
            XCTAssertEqual((error as? CompileError)?.message, "wrong number of closure arguments for callback")
        }
    }

    func testNonEscapingClosureGenericAndPayloadMatching() throws {
        let doc = try compile(#"""
        enum Selection { none, item(string) }
        func translate(value, transform: fn) = transform(value)
        func identity<T>(x: T) -> T = x
        state status = ""
        state selection: Selection = Selection.item("Inbox")
        on load() {
            let prefix = "New "
            let caption = x => prefix + identity(x)
            status = match(selection, Selection.item, label => translate(label, caption), "Nothing")
        }
        Text(status)
        """#)
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: doc, trust: .user))
        runtime.handle("load")
        XCTAssertEqual(runtime.value(of: "status"), .string("New Inbox"))
        XCTAssertThrowsError(try compile("func equal<T>(x: T, y: T) -> bool = x == y\nText(equal(1, \"x\"))"))
        XCTAssertThrowsError(try compile("state callback = x => x\nText(\"unused\")"))
        XCTAssertThrowsError(try compile("enum Choice { value(int) }\nstate c: Choice = Choice.value(\"a\")\nText(\"\")"))
    }

    func testAwaitGroupsUseOrderAndCancelLosingWork() throws {
        var calls: [LoomCall] = []
        var cancellations = 0
        let library = LoomLibrary(name: "fake", summary: "Testing", functions: [
            LoomFunction("request", ["id"], kind: .async, access: .user, summary: "Testing")
        ])
        let host = LoomLibraries.standard.merged(with: LoomLibraries([library]))
        host.implementAsync("fake.request") { _, call in
            calls.append(call)
            call.onCancel { cancellations += 1 }
        }
        let scope = LoomDocumentScope()
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: compile("""
        import fake
        import time
        state outcome = nil
        on allCalls() { try { outcome = await all(fake.request(1), fake.request(2)) } catch err { outcome = err } }
        on raceCalls() { try { outcome = await race(fake.request(1), fake.request(2)) } catch err { outcome = err } }
        on stop() { time.cancelAwaits() }
        Text(outcome)
        """, libraries: host), libraries: scope.libraries(from: host, grants: ["fake.request", "time.cancelAwaits"]), trust: .user))

        runtime.handle("allCalls")
        XCTAssertEqual(runtime.pendingAwaitCount, 2)
        XCTAssertEqual(calls.count, 2)
        calls.last?.reply(.int(2))
        calls.first?.reply(.int(1))
        wait { runtime.value(of: "outcome") == .list([.int(1), .int(2)]) }

        runtime.handle("raceCalls")
        XCTAssertEqual(calls.count, 4)
        calls.last?.fail(.string("network"))
        wait { runtime.value(of: "outcome") == .string("network") }
        XCTAssertEqual(cancellations, 1)

        runtime.handle("allCalls")
        runtime.handle("stop")
        XCTAssertEqual(runtime.pendingAwaitCount, 0)
        XCTAssertEqual(cancellations, 3)

        runtime.libraries = scope.libraries(from: host)
        runtime.handle("allCalls")
        XCTAssertEqual(runtime.value(of: "outcome"), .string("denied"))
        XCTAssertEqual(calls.count, 6)
    }

    func testScopedMessagesAndJournal() throws {
        let source = """
        import events
        import journal
        state received = ""
        on send() { events.send("selected", "one"); journal.print("sent") }
        on message(topic, payload) { received = payload }
        Text(received)
        """
        let document = try compile(source)
        let scope = LoomDocumentScope()
        let other = LoomDocumentScope()
        let first = try XCTUnwrap(LoomHeadlessPage.open(document: document, libraries: scope.libraries(), trust: .user))
        let second = try XCTUnwrap(LoomHeadlessPage.open(document: document, libraries: scope.libraries(), trust: .user))
        let outside = try XCTUnwrap(LoomHeadlessPage.open(document: document, libraries: other.libraries(), trust: .user))
        XCTAssertTrue(scope.attach(first))
        XCTAssertTrue(scope.attach(second))
        XCTAssertTrue(other.attach(outside))
        XCTAssertFalse(other.attach(second))
        first.handle("send")
        wait { second.value(of: "received") == .string("one") }
        XCTAssertEqual(outside.value(of: "received"), .string(""))
        XCTAssertEqual(scope.journalEntries, ["sent"])
        XCTAssertTrue(other.journalEntries.isEmpty)
    }

    func testRestrictedActionStopsAtBudget() throws {
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: compile("""
        state finished = false
        state count = 0
        on work() {
            for i in range(100000) { count += 1 }
            finished = true
        }
        on next() { finished = true }
        Text(count)
        """), trust: .user))
        runtime.handle("work")
        XCTAssertEqual(runtime.value(of: "finished"), .bool(false))
        XCTAssertEqual(runtime.lastActionError, "action instruction limit")
        runtime.handle("next")
        XCTAssertEqual(runtime.value(of: "finished"), .bool(true))
    }

    func testDebuggerPausesAndResumesWithoutRetainingRuntime() throws {
        guard LoomDiagnostics.isAvailable else { return }
        let doc = try compile("""
        state value = 0
        on increment() { value += 1 }
        Text(value)
        """)
        let recorder = LoomDiagnostics()
        let debugger = LoomActionDebugger()
        recorder.actionDebugger = debugger
        debugger.breakpoints = Set(doc.handlers.map(\.action))
        var runtime = recorder.withRecording { LoomHeadlessPage.open(document: doc, trust: .user) }
        runtime?.handle("increment")
        XCTAssertEqual(runtime?.value(of: "value"), .int(0))
        XCTAssertNotNil(debugger.pausedAction)
        debugger.step()
        XCTAssertEqual(runtime?.value(of: "value"), .int(1))
        runtime?.handle("increment")
        weak let weakRuntime = runtime
        runtime = nil
        XCTAssertNil(weakRuntime)
        debugger.continueExecution()
    }

    func testTypedViewLocalAndActionLocalBindings() throws {
        let doc = try compile("""
        type Item { id: string, count: int }
        state items: [Item] = [["id": "a", "count": 2], ["id": "b", "count": 5]]
        state total: int = 0
        on compute() {
            let first: Item = items[0]
            total = first.count
        }
        VStack {
            let filtered: [Item] = filter(items, x => x.count > 1)
            Text(str(filtered.count))
        }
        """)
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: doc, trust: .user))
        XCTAssertTrue(runtime.handle("compute"))
        XCTAssertEqual(runtime.value(of: "total"), .int(2))
        XCTAssertThrowsError(try compile("""
        type Item { id: string }
        VStack {
            let bad: [Item] = 42
            Text(str(bad))
        }
        """))
    }

    func testFunctionCallsWithAndWithoutEnumDeclarations() throws {
        let source = """
        import shared from "./shared.loom"
        state count = 3
        func label(n) = str(shared.twice(n))
        Text(label(count))
        """
        let shared = "func twice(n) = n * 2"
        for extra in ["", "enum Status { idle, busy }"] {
            let doc = try LoomCompiler.compile(source, trust: .user, modules: { _, _ in
                LoomModuleSource(id: "shared.loom", text: shared + "\n" + extra)
            })
            let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: Document(data: doc.encoded()), trust: .user))
            XCTAssertEqual(runtime.root.style.text, "6")
            runtime.set("count", .int(4))
            _ = runtime.flush()
            XCTAssertEqual(runtime.root.style.text, "8")
        }
        let typed = """
        import shared from "./shared.loom"
        state choice = "busy"
        Text(shared.Status.from(choice))
        """
        let doc = try LoomCompiler.compile(typed, trust: .user, modules: { _, _ in
            LoomModuleSource(id: "shared.loom", text: "enum Status { idle, busy }")
        })
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: Document(data: doc.encoded()), trust: .user))
        XCTAssertEqual(runtime.root.style.text, "busy")
    }

    func testModuleExportTypeEnumAllCasesFromAndRecordSpread() throws {
        let models = """
        export enum Filter { all, active, done }
        export type Task { id: string, title: string, done: bool }
        export func markDone(task: Task) -> Task {
            let updated: Task = { ...task, done: true }
            return updated
        }
        export func totalScore(base: int, bonus: int) -> int {
            let doubled = base * 2
            let sum = doubled + bonus
            return sum
        }
        """
        let main = """
        import "./models.loom"
        state active: Filter = Filter.all
        state task: Task = ["id": "t1", "title": "Ship", "done": false]
        state cases = Filter.allCases
        state parsed: Filter? = nil
        state invalid: Filter? = nil
        state score = 0
        on run() {
            task = markDone(task)
            parsed = Filter.from("done")
            invalid = Filter.from("bogus")
            score = totalScore(4, 3)
            active = Filter.done
        }
        VStack {
            for c in Filter.allCases key c {
                Text(c)
            }
        }
        """
        let doc = try LoomCompiler.compile(main, trust: .user, modules: { path, _ in
            guard path == "./models.loom" else { throw CompileError(message: "missing", line: 1, column: 1) }
            return LoomModuleSource(id: "models.loom", text: models)
        })
        let decoded = try Document(data: doc.encoded())
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: decoded, trust: .user))
        XCTAssertEqual(runtime.value(of: "cases"), .list([.string("all"), .string("active"), .string("done")]))
        XCTAssertTrue(runtime.handle("run"))
        XCTAssertEqual(runtime.value(of: "task"), .record(["id": .string("t1"), "title": .string("Ship"), "done": .bool(true)]))
        XCTAssertEqual(runtime.value(of: "parsed"), .string("done"))
        XCTAssertEqual(runtime.value(of: "invalid"), .null)
        XCTAssertEqual(runtime.value(of: "score"), .int(11))
        XCTAssertEqual(runtime.value(of: "active"), .string("done"))
    }

    func testStdlibRegexExtractFindAllParseNumbersAndTimeParts() throws {
        let doc = try compile("""
        import time
        state url = ""
        state vars = []
        state parsedInt: int? = nil
        state parsedDouble: double? = nil
        state badInt: int? = nil
        state badDouble: double? = nil
        state tz = 0
        state utcParts: record? = nil
        state localParts: record? = nil
        on run() {
            url = regexExtract("See https://example.com/loom/42 right now", "https?://[^ ]+") ?? ""
            vars = regexFindAll("Hi {{name}}, welcome to {{chat}} on {{date}}", "\\\\{\\\\{([a-z]+)\\\\}\\\\}", 8, 1)
            parsedInt = parseInt("  -12850 ")
            parsedDouble = parseDouble(" 19.75 ")
            badInt = parseInt("12abc")
            badDouble = parseDouble("NaN")
            tz = time.tzOffset(1795256400)
            utcParts = time.dateParts(1795256400, true)
            localParts = time.dateParts(1795256400)
        }
        Text(url)
        """)
        let decoded = try Document(data: doc.encoded())
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: decoded, libraries: .standard, trust: .user))
        XCTAssertTrue(runtime.handle("run"))
        XCTAssertEqual(runtime.value(of: "url"), .string("https://example.com/loom/42"))
        XCTAssertEqual(runtime.value(of: "vars"), .list([.string("name"), .string("chat"), .string("date")]))
        XCTAssertEqual(runtime.value(of: "parsedInt"), .int(-12850))
        XCTAssertEqual(runtime.value(of: "parsedDouble"), .double(19.75))
        XCTAssertEqual(runtime.value(of: "badInt"), .null)
        XCTAssertEqual(runtime.value(of: "badDouble"), .null)
        XCTAssertEqual(runtime.value(of: "tz"), .int(TimeZone.current.secondsFromGMT(for: Date(timeIntervalSince1970: 1795256400))))
        guard case let .record(parts)? = runtime.value(of: "utcParts") else { return XCTFail("expected dateParts record") }
        XCTAssertEqual(parts["year"], .int(2026))
        XCTAssertEqual(parts["month"], .int(11))
        XCTAssertEqual(parts["day"], .int(21))
        XCTAssertEqual(parts["tzOffset"], .int(0))
        guard case let .record(local)? = runtime.value(of: "localParts") else { return XCTFail("expected localParts record") }
        XCTAssertNotNil(local["hour"])
    }
}
