import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class ProfilerTests: XCTestCase {
    private let factorial = """
    state n = 6
    state xs = [1, 2, 3]
    func fact(k) = k <= 1 ? 1 : k * fact(k - 1)
    func doubled(list) = map(list, x => fact(x) * 2)
    VStack {
        Text("v \\(fact(n))")
        Text("\\(doubled(xs))")
    }
    """

    func testCountsCallsAndTimesPerFunction() throws {
        let doc = try LoomCompiler.compile(factorial, sourceID: "farm.loom")
        let profiler = LoomProfiler()
        let runtime = LoomRustSession(document: doc, profiler: profiler)
        XCTAssertEqual(texts(runtime.root), ["v 720", "[2, 4, 12]"])
        let report = profiler.report(doc, label: "open")
        let fact = try XCTUnwrap(report.rows.first { $0.name == "fact" })
        XCTAssertEqual(fact.kind, .function)
        XCTAssertEqual(fact.calls, 6 + 1 + 2 + 3)
        XCTAssertEqual(fact.site, LoomSourceSite(file: "farm.loom", line: 3, column: 6))
        XCTAssertGreaterThan(fact.totalMs, 0)
        XCTAssertGreaterThanOrEqual(fact.totalMs, fact.selfMs)
        let lambda = try XCTUnwrap(report.rows.first { $0.kind == .lambda })
        XCTAssertEqual(lambda.name, "map lambda in doubled")
        XCTAssertEqual(lambda.site?.line, 4)
        XCTAssertGreaterThanOrEqual(report.evaluations, 2)
        XCTAssertTrue(report.rows.contains { $0.kind == .expression && $0.evaluations > 0 && $0.name.hasPrefix("text.") })
        XCTAssertTrue(report.text().contains("fact  farm.loom:3:6"))

        profiler.reset()
        runtime.set("n", .int(3))
        _ = runtime.flush()
        XCTAssertEqual(texts(runtime.root), ["v 6", "[2, 4, 12]"])
        let update = profiler.report(doc, label: "update")
        XCTAssertEqual(update.rows.first { $0.name == "fact" }?.calls, 3)
        XCTAssertEqual(update.evaluations, update.rows.reduce(0) { $0 + $1.evaluations })
        let json = try JSONEncoder().encode(update)
        XCTAssertEqual(try JSONDecoder().decode(LoomProfiler.Report.self, from: json), update)
    }

    func testDetachedProfilerRecordsNothingAndResultsMatch() throws {
        let doc = try LoomCompiler.compile(factorial)
        let plain = LoomRustSession(document: doc)
        let profiler = LoomProfiler()
        let profiled = LoomRustSession(document: doc, profiler: profiler)
        XCTAssertEqual(texts(plain.root), texts(profiled.root))
        let recorded = profiler.evaluations
        XCTAssertGreaterThan(recorded, 0)
        profiled.profiler = nil
        for k in 1...40 {
            plain.set("n", .int(k % 9))
            profiled.set("n", .int(k % 9))
            _ = plain.flush()
            _ = profiled.flush()
            XCTAssertEqual(texts(plain.root), texts(profiled.root))
        }
        XCTAssertEqual(profiler.evaluations, recorded)
        XCTAssertGreaterThan(profiled.stats.evaluations, recorded)
    }

    func testCallDepthFaultCarriesLoomStackWithSitesAndArguments() throws {
        let doc = try LoomCompiler.compile("""
        state n = 100
        func deep(k) = k <= 0 ? 0 : 1 + deep(k - 1)
        component Cell(value) {
            Text("\\(deep(value))")
        }
        VStack {
            Cell(value: n)
        }
        """, sourceID: "farm.loom")
        let profiler = LoomProfiler()
        var reported: [LoomRuntimeFault] = []
        profiler.onFault = { reported.append($0) }
        let runtime = LoomRustSession(document: doc, profiler: profiler)
        _ = runtime.root
        let fault = try XCTUnwrap(profiler.faults.first)
        XCTAssertEqual(reported, profiler.faults)
        XCTAssertEqual(fault.message, "call depth limit")
        XCTAssertEqual(fault.frames.first?.name, "deep")
        XCTAssertEqual(fault.frames.first?.site, LoomSourceSite(file: "farm.loom", line: 2, column: 6))
        XCTAssertEqual(fault.frames.first?.arguments.count, 1)
        XCTAssertTrue(fault.frames.dropFirst().first?.arguments.first.flatMap(Int.init).map { $0 > 0 && $0 < 100 } ?? false)
        let component = try XCTUnwrap(fault.frames.last)
        XCTAssertEqual(component.kind, .component)
        XCTAssertEqual(component.name, "Cell")
        XCTAssertEqual(component.site?.line, 7)
        let expression = try XCTUnwrap(fault.frames.first { $0.kind == .expression })
        XCTAssertEqual(expression.site?.line, 4)
        XCTAssertTrue(fault.description.contains("at deep (farm.loom:2:6) with "), fault.description)
        XCTAssertTrue(fault.description.contains("at Cell (farm.loom:7:"), fault.description)
    }

    func testInstructionLimitFaultNamesTheLambdaAndItsFunction() throws {
        let doc = try LoomCompiler.compile("""
        state n = 90000
        func spin(k) = reduce(range(0, k), 0, (a, x) => a + x * 2 - 1)
        Text("\\(spin(n))")
        """, trust: .user, sourceID: "spin.loom")
        let profiler = LoomProfiler()
        let runtime = LoomRustSession(document: doc, trust: .user, profiler: profiler)
        _ = runtime.root
        let fault = try XCTUnwrap(profiler.faults.first)
        XCTAssertEqual(fault.message, "expression instruction limit")
        XCTAssertEqual(fault.frames.map(\.name).prefix(2), ["reduce lambda in spin", "spin"])
        XCTAssertEqual(fault.frames.first?.site?.line, 2)
    }

    func testTheTimeLimitStopsAProfiledRuntimeToo() throws {
        let libraries = LoomLibraries([LoomLibrary(name: "probe", summary: "Slow calls", functions: [
            LoomFunction("slow", ["value"], kind: .pure, access: .public, summary: "Wait, then return the value")
        ])])
        var calls = 0
        libraries.implement("probe.slow") { args in
            calls += 1
            Thread.sleep(forTimeInterval: 0.05)
            return args[0]
        }
        let document = try LoomCompiler.compile("""
        import probe
        state steps = range(4000)
        VStack { for i in range(150) { Text("\\(probe.slow(i)) \\(count(filter(steps, x => x > i)))") } }
        """, libraries: libraries, trust: .user)
        let profiler = LoomProfiler()
        let runtime = LoomRustSession(document: document, libraries: libraries, trust: .user, profiler: profiler)
        let message = "evaluation ran longer than \(LoomRuntimeLimits.evaluationSeconds) s"
        XCTAssertEqual(runtime.exceeded, message)
        XCTAssertEqual(profiler.faults.last?.message, message)
        XCTAssertLessThan(calls, 150)
    }

    func testFaultValuesAreRedactedForSecureSlots() throws {
        let doc = try LoomCompiler.compile("""
        state secret = "hunter22"
        func deep(s, k) = k <= 0 ? s : deep(s, k - 1) + ""
        VStack {
            TextField("Password", text: $secret).secure()
            Text(deep(secret, 80))
        }
        """)
        let profiler = LoomProfiler()
        let runtime = LoomRustSession(document: doc, profiler: profiler)
        _ = runtime.root
        let fault = try XCTUnwrap(profiler.faults.first)
        XCTAssertFalse(fault.description.contains("hunter22"))
    }

    func testDebugSymbolsStayOutOfTheBinaryAndEquality() throws {
        let doc = try LoomCompiler.compile(factorial)
        XCTAssertNotNil(doc.symbols)
        XCTAssertFalse(doc.symbols?.exprs.isEmpty ?? true)
        let decoded = try Document(data: doc.encoded())
        XCTAssertNil(decoded.symbols)
        XCTAssertEqual(decoded, doc)
    }

    func testCompileErrorExcerptCountsLoneCarriageReturnAsOneColumn() {
        let source = "a\rb\r\nx\r¿"
        XCTAssertThrowsError(try LoomCompiler.compile(source)) { error in
            XCTAssertEqual((error as? CompileError)?.excerpt(in: source), "2 | x ¿\n  |   ^")
        }
    }

    func testCompileErrorExcerptPointsAtTheColumnOfALongLine() throws {
        let terms = (0..<60).map { "(x * \($0) + y) % 7" }.joined(separator: " + ")
        let source = "state t = 0\nfunc cell(x, y) = \(terms) + bogus(x) + \(terms)\nText(\"\\(cell(t, 2))\")\n"
        var caught: CompileError?
        do { _ = try LoomCompiler.compile(source) } catch { caught = error as? CompileError }
        let error = try XCTUnwrap(caught)
        XCTAssertEqual(error.line, 2)
        let excerpt = try XCTUnwrap(error.excerpt(in: source, width: 80))
        let lines = excerpt.split(separator: "\n").map(String.init)
        XCTAssertEqual(lines.count, 2)
        XCTAssertTrue(lines[0].hasPrefix("2 | …"))
        XCTAssertTrue(lines[0].hasSuffix("…"))
        let caret = try XCTUnwrap(lines[1].firstIndex(of: "^"))
        let offset = lines[1].distance(from: lines[1].startIndex, to: caret)
        XCTAssertTrue(String(Array(lines[0])[offset...]).hasPrefix("bogus("))
        XCTAssertEqual(CompileError.excerpt("a\n\tb c", line: 2, column: 4), "2 |  b c\n  |    ^")
        XCTAssertNil(CompileError.excerpt("a", line: 3, column: 1))
    }
}
