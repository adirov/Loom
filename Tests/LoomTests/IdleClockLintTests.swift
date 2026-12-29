import LoomCompiler
@testable import LoomCore
import XCTest

private final class Clocks {
    var running = 0

    func make(_ intervalMs: Double, _ aligned: Bool, _ fire: @escaping () -> Bool) -> () -> Void {
        running += 1
        return { self.running -= 1 }
    }
}

final class IdleClockLintTests: XCTestCase {
    private func warned(_ source: String) throws -> [Int] {
        var found: [CompileError] = []
        _ = try LoomCompiler.compile("import time\n" + source, warnings: { found.append($0) })
        return found.filter { $0.message.contains("keeps waking the app") }.map(\.line)
    }

    func testAClockThatOnlyAHandlerReadsIsReported() throws {
        let sources = [
            "state now = 0 from time.now(1000)\nText(\"a\")",
            "state now = 0 from time.now()\nText(\"a\")",
            "state ticks = 0 from time.tick(1000)\nText(\"a\")",
            "state ticks = 0 from time.tick(1000, 0, 0)\nText(\"a\")",
            "state ticks = 0 from time.tick(1000, 0.0)\nText(\"a\")",
            "state ticks = 0 from time.tick(1000, nil)\nText(\"a\")",
            "state now = 0 from time.now(1000)\nstate at = 0\non poll() { at = now }\non save() { emit(\"poll\") }\nButton(\"\\(at)\") { emit(\"save\") }",
            "state now = 0 from time.now(1000)\non save() { emit(\"saved\", now) }\nText(\"a\")",
            "state now = 0 from time.now(1000)\nfunc late() = now > 10\non save() { if late() { emit(\"saved\") } }\nButton(\"Save\") { emit(\"save\") }",
            "state now = 0 from time.now(1000)\nstate at = 0\non save() { at = now }\nText(\"\\(at)\")",
            "state now = 0 from time.now(1000)\nstate source = 0\non change(name) { if name == \"source\" && source > 0 { emit(\"loaded\") } else if name == \"at\" { emit(\"at\") } }\nText(\"\\(source)\")",
        ]
        for source in sources { XCTAssertEqual(try warned(source), [2], source) }
    }

    func testAClockThatTheScreenFollowsIsNotReported() throws {
        let sources = [
            "state now = 0 from time.now(1000)\nText(\"\\(now)\")",
            "state now = 0 from time.now(1000)\nfunc left() = 100 - now\nfunc label() = \"\\(left())\"\nText(label())",
            "state now = 0 from time.now(1000)\ncomponent Row(at) { Text(\"\\(at)\") }\nRow(at: now)",
            "state now = 0 from time.now(1000)\nVStack { let left = 100 - now\nText(\"\\(left)\") }",
            "state now = 0 from time.now(1000)\nfor row in [1, 2] { Text(\"\\(row + now)\") }",
            "state ticks = 0 from time.tick(1000)\nRect().opacity(ticks % 2 == 0 ? 1 : 0.5)",
            "state now = 0 from time.now(1000)\nstate seen = 0\nText(\"\\(seen)\").onChange(of: now) { seen += 1 }",
            "state now = 0 from time.now(1000)\nstate seen = 0\nButton(\"\\(seen)\") { seen = now }",
            "state now = 0 from time.now(1000)\nstate seen = 0\non appear() { every(1000) { seen = now } }\nText(\"\\(seen)\")",
            "state now = 0 from time.now(1000)\nstate seen = 0\non save() { await time.sleep(5000); seen = now }\nText(\"\\(seen)\")",
            "state now = 0 from time.now(1000)\nstate seen = 0\non appear() { every(1) { emit(\"poll\") } }\non poll() { seen = now }\nText(\"\\(seen)\")",
            "state now = 0 from time.now(1000)\nstate seen = 0\non appear() { every(1) { emit(\"poll\") } }\non poll() { emit(\"look\") }\non look() { seen = now; emit(\"poll\") }\nText(\"\\(seen)\")",
            "state now = 0 from time.now(1000)\nstate seen = 0\non save() { await time.sleep(5000); emit(\"poll\") }\non poll() { seen = now }\nText(\"\\(seen)\")",
            "state now = 0 from time.now(1000)\nstate seen = 0\non poll() { seen = now }\nButton(\"\\(seen)\") { after(1) { emit(\"poll\") } }",
            "state now = 0 from time.now(1000)\nstate open = false\nstate seen = 0\non poll() { seen = now }\nText(\"\\(seen)\").onChange(of: open) { emit(\"poll\") }",
            "state ticks = 0 from time.tick(1000)\nstate seen = 0\non change(name) { if name == \"ticks\" { seen += 1 } }\nText(\"\\(seen)\")",
            "state ticks = 0 from time.tick(1000)\nstate seen = 0\non change(name) { seen += 1 }\nText(\"\\(seen)\")",
            "state ticks = 0 from time.tick(1000)\nstate seen = 0\non change(name) { if name != \"seen\" { seen += 1 } }\nText(\"\\(seen)\")",
            "state ticks = 0 from time.tick(1000)\nstate age = 0 from time.tick(1000, 0, ticks)\nText(\"\\(age)\")",
            "meta ready = \"ticks\"\nstate ticks = 0 from time.tick(1000)\nText(\"a\")",
            "meta stamp = now\nstate now = 0 from time.now(1000)\nText(\"a\")",
        ]
        for source in sources { XCTAssertEqual(try warned(source), [], source) }
    }

    func testAClockThatStopsOrCanBeStoppedIsNotReported() throws {
        let sources = [
            "state now = 0 from time.now(1000, false)\nText(\"a\")",
            "state open = true\nstate now = 0 from time.now(1000, open)\nText(\"a\")",
            "state ticks = 0 from time.tick(1000, 5)\nText(\"a\")",
            "state count = 3\nstate ticks = 0 from time.tick(1000, count)\nText(\"a\")",
            "state ticks = 0 from time.tick(1000, 0, 0, false)\nText(\"a\")",
        ]
        for source in sources { XCTAssertEqual(try warned(source), [], source) }
    }

    private func messages(_ source: String, _ libraries: LoomLibraries = .standard, trust: LoomTrust = .app) throws -> [String] {
        var found: [String] = []
        _ = try LoomCompiler.compile("import time\n" + source, libraries: libraries, trust: trust, warnings: { found.append($0.message) })
        return found
    }

    private func running(_ source: String, _ libraries: LoomLibraries = .standard, after events: [(name: String, arguments: [Value])] = [], state name: String = "clock") throws -> (clocks: Int, value: Value?) {
        let clocks = Clocks()
        LoomStandardLibrary.clockFactory = clocks.make
        defer { LoomStandardLibrary.clockFactory = nil }
        let document = try LoomCompiler.compile("import time\n" + source, libraries: libraries)
        let runtime = LoomTestPage(document: document, libraries: libraries, trust: .app)
        runtime.activateSources()
        runtime.flush()
        for event in events {
            XCTAssertTrue(runtime.handle(event.name, event.arguments))
            runtime.flush()
        }
        return (clocks.running, runtime.value(of: name))
    }

    func testTheMessages() throws {
        let start = " keeps waking the app for as long as the screen is open and uses its battery, but nothing on the screen reads the state clock. "
        let now = "state clock = 0 from time.now(1000)\nText(\"a\")", tick = "state clock = 0 from time.tick(1000)\nText(\"a\")"
        XCTAssertEqual(try messages(now), ["time.now" + start + "If your host has a current-time function, read it in the action and remove this state (time.media() for an elapsed time). Otherwise pass when the clock should run, by position: time.now(interval, condition), with true as the condition if it is right on purpose"])
        XCTAssertEqual(try messages(tick), ["time.tick" + start + "For an elapsed time read time.media() in the action and remove this state. Otherwise pass when the clock should run, by position: time.tick(interval, 0, 0, condition), with true as the condition if it is right on purpose"])
        XCTAssertEqual(try messages(now, trust: .user), ["time.now" + start + "If your host has a current-time function, read it in the action and remove this state. Otherwise pass when the clock should run, by position: time.now(interval, condition), with true as the condition if it is right on purpose"])
        XCTAssertEqual(try messages(tick, trust: .user), ["time.tick" + start + "Pass when the clock should run, by position: time.tick(interval, 0, 0, condition), with true as the condition if it is right on purpose"])
        XCTAssertThrowsError(try messages("state at = 0\non save() { at = time.media() }\nText(\"a\")", trust: .user))
    }

    func testTheAdviceToPassAConditionStopsAndStartsTheClock() throws {
        for call in ["time.now(1000, open)", "time.tick(1000, 0, 0, open)"] {
            let source = "state open = false\nstate clock = 0 from \(call)\nstate at = 0\non show(value) { open = value }\non save() { at = clock }\nText(\"\\(at)\")"
            XCTAssertEqual(try messages(source), [], call)
            XCTAssertEqual(try running(source).clocks, 0, call)
            XCTAssertEqual(try running(source, after: [("show", [.bool(true)])]).clocks, 1, call)
            XCTAssertEqual(try running(source, after: [("show", [.bool(true)]), ("show", [.bool(false)])]).clocks, 0, call)
        }
    }

    func testTheAdviceToPassTrueKeepsTheClock() throws {
        for call in ["time.now(1000, true)", "time.tick(1000, 0, 0, true)"] {
            let source = "state clock = 0 from \(call)\nstate at = 0\non save() { at = clock }\nText(\"\\(at)\")"
            XCTAssertEqual(try messages(source), [], call)
            XCTAssertEqual(try running(source).clocks, 1, call)
        }
    }

    func testTheAdviceToReadTheTimeInTheActionNeedsNoClock() throws {
        let host = LoomLibrary(name: "host", summary: "Host", functions: [LoomFunction("now", returnType: "double", summary: "Now")])
        let libraries = LoomLibraries([host])
        libraries.implement("host.now") { _ in .double(1234) }
        let read = "state at = 0\non save() { at = host.now() }\nText(\"\\(at)\")"
        XCTAssertEqual(try messages("import host\n" + read, libraries), [])
        let date = try running("import host\n" + read, libraries, after: [("save", [])], state: "at")
        XCTAssertEqual(date.clocks, 0)
        XCTAssertEqual(date.value, .double(1234))

        let media = "state at = 0\non save() { at = time.media() }\nText(\"\\(at)\")"
        XCTAssertEqual(try messages(media), [])
        let uptime = try running(media, after: [("save", [])], state: "at")
        XCTAssertEqual(uptime.clocks, 0)
        XCTAssertGreaterThan(uptime.value?.asDouble ?? 0, 0)
    }

    func testALabelInTheCallIsIgnored() throws {
        func source(_ call: String) -> String { "state open = false\nstate clock = 0 from \(call)\nText(\"a\")" }
        XCTAssertEqual(try LoomCompiler.compile("import time\n" + source("time.tick(1000, running: open)")).sources,
                       try LoomCompiler.compile("import time\n" + source("time.tick(1000, open)")).sources)
        XCTAssertEqual(try running(source("time.tick(1000, running: open)")).clocks, 1)
    }

    func testTheExamplesOfTheGuideWarnAndStaySilent() throws {
        let page = try XCTUnwrap(LoomDocs.page("state")).replacingOccurrences(of: "\r\n", with: "\n")
        let section = try XCTUnwrap(page.components(separatedBy: "### A clock nothing reads").last)
        let blocks = section.components(separatedBy: "```loom\n").dropFirst().map { $0.components(separatedBy: "```")[0] }
        XCTAssertEqual(blocks.count, 2)
        var counts: [Int] = []
        for block in blocks {
            var found: [CompileError] = []
            _ = try LoomCompiler.compile(block, warnings: { found.append($0) })
            counts.append(found.count)
        }
        XCTAssertEqual(counts, [1, 0])
    }
}
