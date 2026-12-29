import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class CostlyCallTests: DocumentCacheTestCase {
    private final class Words: LoomEnvironment, LoomSeedObserver {
        var loomLocale = Locale(identifier: "en_US")
        var word = "one"
        var seeds: [Int] = []

        func localized(_ key: String) -> String { word }
        func seed(_ value: Int) { seeds.append(value) }
    }

    private static let source = """
    state out = ""
    state open = false
    func line(i, w) = "M0 0 " + join(map(range(w), k => str(k * i) + " " + str(k % 7)), " ")
    func kind(x, w) = str(x) + ":" + join(map(range(w), k => str(k) + str(x)), ",")
    func short(i) = "M" + str(i) + " and some more text"
    on draw(i, w) { out = line(i, w) }
    on again(i, w) { out = line(i, w) }
    on show(x) { out = kind(x, 1500) }
    on brief(i) { out = short(i) }
    on choose(x) { out = open ? "closed for the moment" : kind(x, 1500) }
    on toggle() { open = !open }
    VStack { Text("lines") }
    """

    private func document(_ source: String = CostlyCallTests.source, libraries: LoomLibraries? = nil) throws -> Document {
        try LoomCompiler.compile(source, libraries: libraries)
    }

    private func text(_ runtime: LoomRustSession, _ handler: String, _ arguments: [Value] = []) throws -> String {
        runtime.set("out", .null)
        XCTAssertTrue(runtime.handle(handler, arguments))
        return try XCTUnwrap(runtime.value(of: "out")?.asString)
    }

    private func line(_ i: Int, _ w: Int) -> String {
        "M0 0 " + (0..<w).map { "\($0 * i) \($0 % 7)" }.joined(separator: " ")
    }

    func testArgumentsThatPrintDifferentlyStayApart() throws {
        let document = try document()
        let values: [Value] = [.int(1), .double(1), .bool(true), .int(0), .double(0), .double(-0.0), .bool(false), .null, .double(.nan), .double(.infinity), .int(.max), .double(0.1), .string("1"), .string("é"), .string("e\u{301}"), .list([.int(1)])]
        LoomDocumentCache.isEnabled = false
        let plain = LoomRustSession(document: document, trust: .app)
        let expected = try values.map { try text(plain, "show", [$0]) }
        LoomDocumentCache.isEnabled = true
        let runtime = LoomRustSession(document: document, trust: .app)
        for _ in 0..<3 {
            for (value, expected) in zip(values, expected) {
                XCTAssertEqual(Array(try text(runtime, "show", [value]).utf8), Array(expected.utf8), "\(value)")
            }
        }
    }

    func testAnotherBranchIsNotTakenForTheCall() throws {
        let runtime = LoomRustSession(document: try document(), trust: .app)
        let shown = try text(runtime, "choose", [.int(2)])
        for _ in 0..<3 {
            _ = runtime.handle("toggle")
            XCTAssertEqual(try text(runtime, "choose", [.int(2)]), "closed for the moment")
            _ = runtime.handle("toggle")
            XCTAssertEqual(try text(runtime, "choose", [.int(2)]), shown)
        }
    }

    func testAChangedLanguageLocaleAndStateReachTheText() throws {
        let words = Words()
        let runtime = LoomRustSession(document: try document("""
        state out = ""
        state n = 1
        func named(i) = join(map(range(1500), k => l10n("Word") + str(k * i)), " ")
        func counted(i) = join(map(range(1500), k => formatNumber(k * i + 1000)), " ")
        func stated(i) = join(map(range(1500), k => str(k * i + n)), " ")
        on name(i) { out = named(i) }
        on number(i) { out = counted(i) }
        on state(i) { out = stated(i) }
        on next() { n = n + 1 }
        VStack { Text("words") }
        """), environment: words, trust: .app)
        for (word, locale, separator) in [("one", "en_US", ","), ("two", "de_DE", "."), ("one", "en_US", ",")] {
            words.word = word
            words.loomLocale = Locale(identifier: locale)
            for _ in 0..<2 {
                XCTAssertTrue(try text(runtime, "name", [.int(2)]).hasPrefix("\(word)0 \(word)2 "))
                XCTAssertTrue(try text(runtime, "number", [.int(2)]).hasPrefix("1\(separator)000 1\(separator)002 "))
            }
        }
        for n in 1...3 {
            XCTAssertTrue(try text(runtime, "state", [.int(2)]).hasPrefix("\(n) \(n + 2) "))
            _ = runtime.handle("next")
        }
    }

    func testHostFunctionsAndSeedsRunForEveryCall() throws {
        let names = LoomLibrary(name: "names", summary: "Names.", functions: [
            LoomFunction("of", ["index"], kind: .pure, access: .public, summary: "Name."),
        ])
        let libraries = LoomLibraries.standard.merged(with: LoomLibraries([names]))
        var asked = 0, answer = "a"
        libraries.implement("names.of") { _ in
            asked += 1
            return .string(answer)
        }
        let words = Words()
        let runtime = LoomRustSession(document: try document("""
        import names
        state out = ""
        func inside(i) = join(map(range(1500), k => names.of(k) + str(k * i)), " ")
        func plain(x, w) = join(map(range(w), k => str(x) + str(k)), " ")
        func seeded(i) = join(map(range(1500), k => str(random(k, 9))), " ") + str(i)
        on host(i) { out = inside(i) }
        on argument(i) { out = plain(names.of(i), 1500) }
        on seed(i) { out = seeded(i) }
        VStack { Text("names") }
        """, libraries: libraries), environment: words, libraries: libraries, trust: .app)
        for name in ["a", "b"] {
            answer = name
            asked = 0
            XCTAssertTrue(try text(runtime, "host", [.int(2)]).hasPrefix("\(name)0 \(name)2 "))
            XCTAssertGreaterThanOrEqual(asked, 1500)
            for call in 1...3 {
                asked = 0
                XCTAssertTrue(try text(runtime, "argument", [.int(2)]).hasPrefix("\(name)0 \(name)1 "))
                XCTAssertEqual(asked, 1, "call \(call)")
            }
        }
        for _ in 0..<3 {
            words.seeds = []
            _ = try text(runtime, "seed", [.int(2)])
            XCTAssertGreaterThanOrEqual(words.seeds.count, 1500)
        }
    }

    func testViewsWithOtherLanguagesAndHostFunctionsKeepTheirOwnTexts() throws {
        let names = LoomLibrary(name: "names", summary: "Names.", functions: [
            LoomFunction("of", ["index"], kind: .pure, access: .public, summary: "Name."),
            LoomFunction("step", ["index"], kind: .pure, access: .public, summary: "Step."),
        ])
        func libraries(_ name: String, _ step: Int) -> LoomLibraries {
            let libraries = LoomLibraries.standard.merged(with: LoomLibraries([names]))
            libraries.implement("names.of") { _ in .string(name) }
            libraries.implement("names.step") { _ in .int(step) }
            return libraries
        }
        let here = Words(), there = Words()
        there.word = "two"
        there.loomLocale = Locale(identifier: "de_DE")
        let known = [libraries("a", 3), libraries("b", 5)]
        let document = try document("""
        import names
        state out = ""
        state scale = 1
        func line(i, w) = join(map(range(w), k => str(k * i)), " ")
        func named(i) = join(map(range(1500), k => l10n("Word") + str(k * i)), " ")
        func counted(i) = join(map(range(1500), k => formatNumber(k * i + 1000)), " ")
        func inside(i) = join(map(range(1500), k => names.of(k) + str(k * i)), " ")
        on name(i) { out = named(i) }
        on number(i) { out = counted(i) }
        on host(i) { out = inside(i) }
        on argument(i) { out = line(names.step(i), 1500) }
        on word() { out = line(count(l10n("Word")) + (l10n("Word") == "two" ? 4 : 0), 1500) }
        on slot() { out = line(scale, 1500) }
        VStack { Text("views") }
        """, libraries: known[0])
        let views = [
            LoomRustSession(document: document, environment: here, initialState: ["scale": .int(2)], libraries: known[0], trust: .app),
            LoomRustSession(document: document, environment: there, initialState: ["scale": .int(6)], libraries: known[1], trust: .app),
        ]
        let expected: [[(handler: String, arguments: [Value], start: String)]] = [
            [("name", [.int(2)], "one0 one2 "), ("number", [.int(2)], "1,000 1,002 "), ("host", [.int(2)], "a0 a2 "), ("argument", [.int(2)], "0 3 6 "), ("word", [], "0 3 6 "), ("slot", [], "0 2 4 ")],
            [("name", [.int(2)], "two0 two2 "), ("number", [.int(2)], "1.000 1.002 "), ("host", [.int(2)], "b0 b2 "), ("argument", [.int(2)], "0 5 10 "), ("word", [], "0 7 14 "), ("slot", [], "0 6 12 ")],
        ]
        for _ in 0..<3 {
            for (view, calls) in zip(views, expected) {
                for call in calls {
                    let shown = try text(view, call.handler, call.arguments)
                    XCTAssertTrue(shown.hasPrefix(call.start), "\(call.handler): \(shown.prefix(24))")
                }
            }
        }
    }

    func testLimitsErrorsAndStatisticsAreTheSameWithAndWithoutTheStore() throws {
        let document = try document("""
        state out = ""
        state seed = 1
        state rounds = 0
        func line(i, w) = "M0 0 " + join(map(range(w), k => str(k * i) + " " + str(k % 7)), " ")
        func endless(i) = join(map(range(3000), k => join(map(range(3000), j => str(j * k * i)), "")), "")
        on draw(i) { out = line(i, 1500); seed = i }
        on many(n) { for x in range(n) { out = line(x % 3 + 1, 1500); rounds = rounds + 1 } }
        on fail(i) { out = endless(i) }
        VStack { Text(line(seed, 1500)); for i in range(4) { Text(line(i + seed % 2, 1500)) } }
        """)
        func run(_ enabled: Bool) throws -> [String] {
            LoomDocumentCache.purge()
            LoomDocumentCache.isEnabled = enabled
            let runtime = LoomRustSession(document: document, trust: .app)
            var seen: [String] = []
            for round in 0..<60 {
                XCTAssertTrue(runtime.handle("draw", [.int(round % 3 + 1)]))
                if round % 20 == 0 {
                    XCTAssertTrue(runtime.handle("many", [.int(200)]))
                    XCTAssertTrue(runtime.handle("fail", [.int(round)]))
                }
                _ = runtime.flush()
                let stats = runtime.stats
                seen.append("\(stats.evaluations) \(stats.flushes) \(stats.rowUpdates) \(stats.elements) \(runtime.exceeded ?? "-") \(runtime.lastActionError ?? "-") \(runtime.value(of: "rounds")?.text ?? "-") \(runtime.value(of: "out")?.text ?? "-")")
            }
            return seen
        }
        XCTAssertEqual(try run(true), try run(false))
    }

    func testBuiltinsWithAnotherAnswerInAnotherEnvironmentAreKnown() {
        let here = Words(), there = Words()
        there.word = "two"
        there.loomLocale = Locale(identifier: "de_DE")
        let samples: [[Value]] = [[], [.int(3)], [.double(1234.5)], [.string("Word")], [.string("%d items"), .int(3)], [.double(1234.5), .string("EUR")], [.int(3), .string("one"), .string("many")], [.list([.string("b"), .string("a")])], [.int(1_700_000_000), .string("short")]]
        for builtin in Builtin.allCases where !builtin.requiresEnvironment && ![.plural, .random].contains(builtin) {
            for arguments in samples {
                XCTAssertEqual(VM.call(builtin, arguments, here).text, VM.call(builtin, arguments, there).text, "\(builtin) \(arguments)")
            }
        }
        XCTAssertEqual(here.seeds, [])
    }

    func testAFailedCallIsNotKept() throws {
        let runtime = LoomRustSession(document: try document("""
        state out = ""
        func deep(n) = n <= 0 ? "" : deep(n - 1) + "x"
        func endless(i) = join(map(range(3000), k => join(map(range(3000), j => str(j * k * i)), "")), "")
        on fail(i) { out = endless(i) }
        on fine() { out = deep(8) }
        VStack { Text("limits") }
        """), trust: .app)
        for _ in 0..<2 {
            XCTAssertTrue(runtime.handle("fail", [.int(2)]))
            XCTAssertNil(runtime.value(of: "out")?.asString)
            XCTAssertEqual(try text(runtime, "fine"), "xxxxxxxx")
        }
    }

    func testScreensThatRepeatACallShowTheSameTextsWithAndWithoutTheStore() throws {
        let document = try document("""
        state out = ""
        state row = 1
        func points(i) = join(map(range(1500), k => str(k * i) + " " + str(k % 7)), " ")
        func path(i) = "M" + points(i)
        on draw(i) { row = i }
        component Line(shape) { VStack { Text(shape); Text(shape); Text(count(shape) > 0 ? shape : "") } }
        VStack { Line(shape: path(row)); Text(path(row)); Text(path(row + 1)) }
        """)
        func shown(_ enabled: Bool) -> [String] {
            LoomDocumentCache.purge()
            LoomDocumentCache.isEnabled = enabled
            let runtime = LoomRustSession(document: document, trust: .app)
            return (0..<40).flatMap { step -> [String] in
                XCTAssertTrue(runtime.handle("draw", [.int(step % 4)]))
                _ = runtime.flush()
                return texts(runtime.root)
            }
        }
        let expected = shown(false)
        XCTAssertEqual(expected.count, 200)
        XCTAssertEqual(shown(true), expected)
    }

    func testTheMemoryIsLimited() throws {
        let document = try document()
        let runtime = LoomRustSession(document: document, trust: .app)
        _ = try text(runtime, "draw", [.int(1), .int(1500)])
        let before = LoomDocumentCache.statistics.bytes
        for i in 2...200 {
            XCTAssertEqual(try text(runtime, "draw", [.int(i), .int(1500)]), line(i, 1500))
            XCTAssertLessThanOrEqual(LoomDocumentCache.statistics.bytes, before + (512 << 10))
        }
        LoomDocumentCache.byteLimit = 1
        XCTAssertEqual(LoomDocumentCache.statistics.bytes, 0)
        XCTAssertEqual(try text(runtime, "draw", [.int(3), .int(1500)]), line(3, 1500))
        XCTAssertEqual(LoomDocumentCache.statistics.bytes, 0)
    }

    func testViewsOnSeveralThreadsGetTheirOwnTexts() throws {
        let document = try document()
        let expected = (0..<24).map { line($0, 1500) }
        let lock = NSLock()
        var wrong: [String] = []
        DispatchQueue.concurrentPerform(iterations: 8) { thread in
            let runtime = LoomRustSession(document: document, trust: .app)
            for step in 0..<96 {
                let i = (step * 5 + thread) % 24
                let done = runtime.handle(step % 2 == 0 ? "draw" : "again", [.int(i), .int(1500)])
                if !done || runtime.value(of: "out")?.asString != expected[i] {
                    lock.lock()
                    wrong.append("\(thread) \(step)")
                    lock.unlock()
                }
            }
        }
        XCTAssertEqual(wrong, [])
    }
}
