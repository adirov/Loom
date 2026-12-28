import AppKit
import Foundation
import XCTest
import LoomCompiler
import LoomCore
import LoomTools
import LoomUI

final class LiveStubsBuildTests: XCTestCase {
    func testStubsExistOnlyInDebugBuilds() {
        #if DEBUG
        XCTAssertNotNil(NSClassFromString("LoomTools.LoomLiveStubs"))
        #else
        XCTAssertNil(NSClassFromString("LoomTools.LoomLiveStubs"))
        #endif
    }

    func testEveryStubPathIsDebugOnly() throws {
        let sources = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("Sources")
        let stubs = try String(contentsOf: sources.appendingPathComponent("LoomTools/LiveStubs.swift"), encoding: .utf8).trimmingCharacters(in: .whitespacesAndNewlines)
        XCTAssertTrue(stubs.hasPrefix("#if DEBUG\n"))
        XCTAssertTrue(stubs.hasSuffix("#endif"))
        for file in ["LoomCore/Library.swift", "LoomCore/Runtime.swift"] {
            let lines = try String(contentsOf: sources.appendingPathComponent(file), encoding: .utf8).components(separatedBy: "\n")
            let stubLines = Self.lines(lines, matching: ["stubs", "fillingStubs"])
            XCTAssertFalse(stubLines.isEmpty, file)
            for index in stubLines {
                XCTAssertTrue(Self.isDebugOnly(lines, index), "\(file):\(index + 1) \(lines[index])")
            }
        }
    }

    static func lines(_ lines: [String], matching words: [String]) -> [Int] {
        lines.indices.filter { index in words.contains { lines[index].range(of: "\\b\($0)\\b", options: .regularExpression) != nil } }
    }

    static func isDebugOnly(_ lines: [String], _ target: Int) -> Bool {
        var stack: [Bool] = []
        for line in lines[..<target] {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if trimmed.hasPrefix("#if ") {
                stack.append(trimmed == "#if DEBUG")
            } else if trimmed.hasPrefix("#else") || trimmed.hasPrefix("#elseif") {
                if !stack.isEmpty { stack[stack.count - 1] = false }
            } else if trimmed.hasPrefix("#endif") {
                _ = stack.popLast()
            }
        }
        return stack.contains(true)
    }
}

#if DEBUG
final class LiveStubsTests: XCTestCase {
    private var root: URL!
    private var directory: URL!
    private var bundled: URL!
    private var declarations: URL!
    private let compilers = (LoomCompilation.compile, LoomCompilation.compileWithModules)
    private var registry: LoomLiveRegistry?
    private var subscriptions: [LoomLiveRevisions.Subscription] = []
    private var events: [LoomLiveStubs.Event] = []
    private var screen: String? = "screen"

    private static let demo = LoomLibrary(name: "demo", summary: "Demo functions that have no implementation yet.", functions: [
        LoomFunction("demo.greeting", ["name"], optional: 1, kind: .source, access: .app, summary: "A greeting."),
        LoomFunction("demo.wave", ["name"], kind: .action, access: .app, summary: "Waves."),
        LoomFunction("demo.fetch", [], kind: .async, access: .app, returnType: "string", summary: "Fetches a string."),
        LoomFunction("demo.shout", ["text"], kind: .pure, access: .app, returnType: "string", summary: "Shouts.")
    ])

    private static let screenSource = """
    import demo

    state greeting = "initial" from demo.greeting("Ann")
    state waved = 0
    state fetched = "none"

    on wave() { demo.wave("Ann") }
    on waved(count) { waved = count }
    on fetch() {
        try {
            fetched = await demo.fetch()
        } catch cause {
            fetched = "error: " + str(cause)
        }
    }

    VStack {
        Text(greeting).id("greeting")
        Text(demo.shout("hi")).id("shout")
    }
    """

    override func setUp() {
        super.setUp()
        let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
        root = caches.appendingPathComponent("loom-live-stubs-tests/\(UUID().uuidString)")
        directory = root.appendingPathComponent("packages/Demo/Sources/Demo/Loom")
        bundled = root.appendingPathComponent("bundle/Loom")
        declarations = root.appendingPathComponent("packages/Demo/Sources/Demo/Resources/Libraries.json")
        for folder in [directory, bundled, declarations.deletingLastPathComponent()] {
            try? FileManager.default.createDirectory(at: folder!, withIntermediateDirectories: true)
        }
        LoomCompilation.useInProcessCompiler()
    }

    override func tearDown() {
        subscriptions.removeAll()
        registry = nil
        (LoomCompilation.compile, LoomCompilation.compileWithModules) = compilers
        try? FileManager.default.removeItem(at: root)
        super.tearDown()
    }

    private func write(_ text: String, to url: URL) throws {
        try Data(text.utf8).write(to: url, options: .atomic)
    }

    private func readDeclarations() -> LoomLibraries? {
        guard let text = try? String(contentsOf: declarations, encoding: .utf8) else { return nil }
        let libraries = LoomLibraries.standard.merged(with: LoomLibraries())
        if text.contains("demo") { libraries.declare(Self.demo) }
        return libraries
    }

    private func waitUntil(_ timeout: TimeInterval = 10, _ predicate: () -> Bool) -> Bool {
        let deadline = Date().addingTimeInterval(timeout)
        while !predicate() && Date() < deadline {
            RunLoop.current.run(until: Date().addingTimeInterval(0.01))
        }
        return predicate()
    }

    private func makeRegistry(declared: Bool) throws -> LoomLiveRegistry {
        try write(declared ? "[\"demo\"]" : "[]", to: declarations)
        try write(Self.screenSource, to: directory.appendingPathComponent("screen.loom"))
        try write("Text(\"bundled\")", to: bundled.appendingPathComponent("screen.loom"))
        let registry = LoomLiveRegistry(root: root, prelude: "", libraries: .standard, librariesPath: "packages/Demo/Sources/Demo/Resources/Libraries.json",
                                        readLibraries: { [weak self] in self?.readDeclarations() }, tooling: LoomHostTooling(sourceDirectories: ["packages"]))
        self.registry = registry
        subscriptions.append(registry.revisions.subscribe(id: "screen") {})
        registry.register(id: "screen", bundledSource: bundled.appendingPathComponent("screen.loom"))
        return registry
    }

    private func makeStubs(_ registry: LoomLiveRegistry) -> LoomLiveStubs {
        LoomLiveStubs(registry: registry, screenID: { [weak self] _ in self?.screen }, report: { [weak self] event, _ in self?.events.append(event) })
    }

    private func stubbed(_ registry: LoomLiveRegistry) throws -> (LoomLiveStubs, LoomView) {
        let stubs = makeStubs(registry), libraries = LoomLibraries.standard.merged(with: LoomLibraries())
        libraries.stubs = { stubs.libraries }
        return (stubs, view(try XCTUnwrap(publishedDocument(registry)), libraries: libraries))
    }

    private func view(_ document: Document, libraries: LoomLibraries, trust: LoomTrust = .app) -> LoomView {
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.libraries = libraries
        let view = LoomView(document: document, context: context, frame: NSRect(x: 0, y: 0, width: 300, height: 200), trust: trust, startsSources: true)
        view.updateNow()
        return view
    }

    private func publishedDocument(_ registry: LoomLiveRegistry) -> Document? {
        registry.revisions.snapshot(for: "screen")?.document
    }

    func testEditingTheDeclarationsRepublishesADocumentThatCallsANewFunction() throws {
        let registry = try makeRegistry(declared: false)
        var librariesChanged = 0
        subscriptions.append(registry.observeLibraries { librariesChanged += 1 })
        RunLoop.current.run(until: Date().addingTimeInterval(0.5))
        XCTAssertNil(publishedDocument(registry), "the document calls demo.* before it is declared")
        XCTAssertFalse(registry.declarationsChanged)

        try write("[\"demo\"]", to: declarations)
        XCTAssertTrue(waitUntil { librariesChanged == 1 && publishedDocument(registry) != nil })
        XCTAssertTrue(registry.declarationsChanged)
        XCTAssertNotNil(registry.libraries.function("demo.greeting", kind: .source))
        XCTAssertTrue(try XCTUnwrap(publishedDocument(registry)).functions.contains("demo.greeting"))

        try write("[]", to: declarations)
        XCTAssertTrue(waitUntil { librariesChanged == 2 })
        XCTAssertFalse(registry.declarationsChanged)
        XCTAssertNil(registry.libraries.function("demo.greeting"))

        try write(Self.screenSource.replacingOccurrences(of: "\"initial\"", with: "\"again\""), to: directory.appendingPathComponent("screen.loom"))
        RunLoop.current.run(until: Date().addingTimeInterval(0.5))
        try write("[\"demo\"]", to: declarations)
        XCTAssertTrue(waitUntil { librariesChanged == 3 && publishedDocument(registry)?.state.first { $0.name == "greeting" }?.initial == .string("again") })
    }

    func testStubServesMockDataToSourcesPureFunctionsAndAsyncCalls() throws {
        let registry = try makeRegistry(declared: true)
        try write("""
        {"libraries": {"demo.greeting": "Hello from the mock", "demo.shout": "HI!", "demo.fetch": {"value": "fetched from the mock"}}}
        """, to: directory.appendingPathComponent("screen.mock.json"))
        XCTAssertTrue(waitUntil { publishedDocument(registry) != nil })
        let (stubs, view) = try stubbed(registry)

        XCTAssertEqual(view.runtime.value(of: "greeting"), .string("Hello from the mock"))
        XCTAssertEqual(view.element(id: "shout")?.style.text, "HI!")
        XCTAssertTrue(view.runtime.handle("fetch"))
        XCTAssertTrue(waitUntil { view.runtime.value(of: "fetched") == .string("fetched from the mock") })
        XCTAssertTrue(events.contains { $0.function == "demo.greeting" && $0.kind == .source && $0.warning == nil && $0.mock == "screen.mock.json" })
        XCTAssertEqual(stubs.events.first { $0.function == "demo.greeting" }?.line, "stub: demo.greeting(\"Ann\")")
    }

    func testAsyncStubWaitsForTheMockDelayBeforeAReply() throws {
        try assertDelayedFetch("{\"value\": \"ready\", \"delayMs\": 300}", ends: "ready")
    }

    func testAsyncStubWaitsForTheMockDelayBeforeAnError() throws {
        try assertDelayedFetch("{\"error\": \"offline\", \"delayMs\": 300}", ends: "error: offline")
    }

    private func assertDelayedFetch(_ mock: String, ends expected: String, file: StaticString = #filePath, line: UInt = #line) throws {
        let registry = try makeRegistry(declared: true)
        try write("{\"libraries\": {\"demo.fetch\": \(mock)}}", to: directory.appendingPathComponent("screen.mock.json"))
        XCTAssertTrue(waitUntil { publishedDocument(registry) != nil }, file: file, line: line)
        let (_, view) = try stubbed(registry)

        let start = ProcessInfo.processInfo.systemUptime
        XCTAssertTrue(view.runtime.handle("fetch"), file: file, line: line)
        XCTAssertEqual(view.runtime.value(of: "fetched"), .string("none"), file: file, line: line)
        XCTAssertTrue(waitUntil { view.runtime.value(of: "fetched") != .string("none") }, file: file, line: line)
        XCTAssertGreaterThanOrEqual(ProcessInfo.processInfo.systemUptime - start, 0.3, file: file, line: line)
        XCTAssertEqual(view.runtime.value(of: "fetched"), .string(expected), file: file, line: line)
    }

    func testActionStubLogsTheCallAndAnswersFromTheMock() throws {
        let registry = try makeRegistry(declared: true)
        try write("""
        {"libraries": {"demo.wave": {"reply": {"handler": "waved", "args": [3]}}}}
        """, to: directory.appendingPathComponent("screen.mock.json"))
        XCTAssertTrue(waitUntil { publishedDocument(registry) != nil })
        let (_, view) = try stubbed(registry)

        XCTAssertTrue(view.runtime.handle("wave"))
        XCTAssertTrue(waitUntil { view.runtime.value(of: "waved") == .int(3) })
        let action = try XCTUnwrap(events.first { $0.kind == .action })
        XCTAssertEqual(action.line, "stub: demo.wave(\"Ann\")")
        XCTAssertEqual(action.screen, "screen")
    }

    func testMissingMockKeepsTheInitialValueReturnsTypedEmptyValuesAndWarns() throws {
        let registry = try makeRegistry(declared: true)
        XCTAssertTrue(waitUntil { publishedDocument(registry) != nil })
        let (_, view) = try stubbed(registry)

        XCTAssertEqual(view.runtime.value(of: "greeting"), .string("initial"))
        XCTAssertEqual(view.element(id: "shout")?.style.text, "")
        XCTAssertTrue(view.runtime.handle("fetch"))
        XCTAssertTrue(waitUntil { view.runtime.value(of: "fetched") == .string("") })
        let warning = try XCTUnwrap(events.first { $0.function == "demo.greeting" }?.warning)
        XCTAssertEqual(warning, "no screen.mock.json")
        XCTAssertEqual(events.filter { $0.function == "demo.greeting" }.count, 1)
    }

    func testEditingTheMockUpdatesLiveSources() throws {
        let registry = try makeRegistry(declared: true)
        let mock = directory.appendingPathComponent("screen.mock.json")
        try write("{\"libraries\": {\"demo.greeting\": \"first\"}}", to: mock)
        XCTAssertTrue(waitUntil { publishedDocument(registry) != nil })
        let (_, view) = try stubbed(registry)
        XCTAssertEqual(view.runtime.value(of: "greeting"), .string("first"))

        try write("{\"libraries\": {\"demo.greeting\": \"second\"}}", to: mock)
        XCTAssertTrue(waitUntil { view.runtime.value(of: "greeting") == .string("second") })
    }

    func testEditingTheMockDropsPendingPublications() throws {
        let registry = try makeRegistry(declared: true)
        let mock = directory.appendingPathComponent("screen.mock.json")
        try write("""
        {"libraries": {"demo.greeting": {"value": "first", "publish": [{"value": "late first", "delayMs": 800}]}}}
        """, to: mock)
        XCTAssertTrue(waitUntil { publishedDocument(registry) != nil })
        let (stubs, view) = try stubbed(registry)
        XCTAssertEqual(view.runtime.value(of: "greeting"), .string("first"))

        try write("{\"libraries\": {\"demo.greeting\": \"second\"}}", to: mock)
        stubs.mocksChanged()
        XCTAssertEqual(view.runtime.value(of: "greeting"), .string("second"))
        RunLoop.current.run(until: Date().addingTimeInterval(1.2))
        XCTAssertEqual(view.runtime.value(of: "greeting"), .string("second"))
    }

    func testRealImplementationReplacesTheStub() throws {
        let registry = try makeRegistry(declared: true)
        try write("{\"libraries\": {\"demo.greeting\": \"from the mock\"}}", to: directory.appendingPathComponent("screen.mock.json"))
        XCTAssertTrue(waitUntil { publishedDocument(registry) != nil })
        let document = try XCTUnwrap(publishedDocument(registry))
        let stubs = makeStubs(registry)
        let base = LoomLibraries.standard.merged(with: LoomLibraries())
        base.stubs = { stubs.libraries }
        let stubbed = view(document, libraries: base)
        XCTAssertEqual(stubbed.runtime.value(of: "greeting"), .string("from the mock"))

        let implemented = LoomLibraries([Self.demo])
        implemented.implementSource("demo.greeting") { arguments, _, emit in
            emit(.string("Hello, \(arguments.first?.text ?? "")"))
            return {}
        }
        events.removeAll()
        stubbed.install(libraries: base.merged(with: implemented))
        stubbed.updateNow()
        XCTAssertTrue(waitUntil { stubbed.runtime.value(of: "greeting") == .string("Hello, Ann") })

        let fresh = view(document, libraries: base.merged(with: implemented))
        XCTAssertEqual(fresh.runtime.value(of: "greeting"), .string("Hello, Ann"))
        XCTAssertFalse(events.contains { $0.function == "demo.greeting" })
    }

    func testStubsNeedAppTrustAndAreNotGranted() throws {
        let registry = try makeRegistry(declared: true)
        try write("{\"libraries\": {\"demo.greeting\": \"from the mock\"}}", to: directory.appendingPathComponent("screen.mock.json"))
        XCTAssertTrue(waitUntil { publishedDocument(registry) != nil })
        let stubs = makeStubs(registry)
        let libraries = LoomLibraries.standard.merged(with: LoomLibraries())
        libraries.stubs = { stubs.libraries }
        XCTAssertNil(libraries.granted(["demo.greeting"]).stubs)
        let user = view(try XCTUnwrap(publishedDocument(registry)), libraries: libraries, trust: .user)
        XCTAssertEqual(user.runtime.value(of: "greeting"), .string("initial"))
        XCTAssertTrue(events.isEmpty)
    }

    func testUnknownScreenFallsBackToAnOpenScreensMock() throws {
        let registry = try makeRegistry(declared: true)
        try write("{\"libraries\": {\"demo.greeting\": \"open screen mock\"}}", to: directory.appendingPathComponent("screen.mock.json"))
        XCTAssertTrue(waitUntil { publishedDocument(registry) != nil })
        screen = nil
        let (_, view) = try stubbed(registry)
        XCTAssertEqual(view.runtime.value(of: "greeting"), .string("open screen mock"))
        XCTAssertEqual(events.first { $0.function == "demo.greeting" }?.screen, "screen")
    }

    func testTypedEmptyValues() {
        XCTAssertEqual(LoomLiveStubs.empty("string"), .string(""))
        XCTAssertEqual(LoomLiveStubs.empty("int"), .int(0))
        XCTAssertEqual(LoomLiveStubs.empty("bool"), .bool(false))
        XCTAssertEqual(LoomLiveStubs.empty("[string]"), .list([]))
        XCTAssertEqual(LoomLiveStubs.empty("record"), .record(LoomRecord()))
        XCTAssertEqual(LoomLiveStubs.empty("int?"), .null)
        XCTAssertEqual(LoomLiveStubs.empty(nil), .null)
    }
}
#endif
