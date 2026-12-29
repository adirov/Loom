import Foundation
import LoomCompiler
import LoomCore

public struct LoomTestReport: Encodable {
    public struct Result: Encodable {
        public let file: String
        public let name: String
        public let scenario: String?
        public let line: Int
        public let error: String?
        public var passed: Bool { error == nil }
    }

    public let tests: [Result]
    public var passed: Int { tests.filter(\.passed).count }
    public var failed: Int { tests.count - passed }

    private enum CodingKeys: String, CodingKey { case tests, passed, failed }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(tests, forKey: .tests)
        try container.encode(passed, forKey: .passed)
        try container.encode(failed, forKey: .failed)
    }
}

extension LoomTestReport {
    static func testFiles(_ path: URL) throws -> [URL] {
        let data = try LoomToolRequest.run("testFiles", ["path": LoomPortableCheck.followingLink(path).path])
        return try JSONDecoder().decode([String].self, from: data).map { URL(fileURLWithPath: $0) }
    }

    @_spi(LoomDesktop) public static func compileFixture(_ file: URL, source text: String? = nil, _ compile: (String) throws -> Document) throws -> Document {
        let source = try text ?? String(contentsOf: file, encoding: .utf8)
        do {
            return try compile(source)
        } catch let error as CompileError where error.isViewlessModule {
            return try compile(source + "\nSpacer()\n")
        }
    }

    static func loadFixture(_ file: URL) throws -> [LoomFixtureBlock] {
        let source = try String(contentsOf: file, encoding: .utf8)
        let blocks = try LoomFixtureBlock.parse(source, keyword: "test")
        guard !blocks.isEmpty else { throw LoomToolError("expected at least one test") }
        return blocks
    }

    static func fixtureScreen(for file: URL) -> URL {
        file.deletingPathExtension().deletingPathExtension().appendingPathExtension("loom")
    }

    static func filterCases(_ blocks: [LoomFixtureBlock], filter: String?) -> [LoomFixtureBlock] {
        blocks.filter { test in filter.map { $0.isEmpty || test.name.localizedCaseInsensitiveContains($0) } ?? true }
    }

    @_spi(LoomDesktop) public static func run(_ path: URL, filter: String?, scenario selected: String?,
                           open: (URL) throws -> (LoomScenario) throws -> LoomTestScreen) throws -> LoomTestReport {
        let files = try testFiles(path)
        var results: [LoomTestReport.Result] = []
        for file in files {
            do {
                let blocks = try loadFixture(file)
                let cases = filterCases(blocks, filter: filter)
                if cases.isEmpty { continue }
                let screen = fixtureScreen(for: file)
                let make: (LoomScenario) throws -> LoomTestScreen
                do {
                    make = try open(screen)
                } catch let error as CompileError {
                    results.append(.init(file: error.file ?? screen.path, name: "\(file.lastPathComponent) did not run, the screen does not compile",
                                         scenario: selected, line: error.line, error: error.message))
                    continue
                }
                let scenarios = try LoomScenarioFile.load(beside: screen)
                results += run(cases, file: file.path, selected: selected, scenarios: scenarios, screen: make)
            } catch {
                results.append(.init(file: file.path, name: file.lastPathComponent, scenario: selected,
                                     line: (error as? CompileError)?.line ?? 1, error: String(describing: error)))
            }
        }
        guard !results.isEmpty else { throw LoomToolError("no tests matched \(filter ?? "the selection")") }
        return LoomTestReport(tests: results)
    }

    static func run(_ cases: [LoomFixtureBlock], file: String, selected: String?, scenarios: LoomScenarioFile,
                    screen open: (LoomScenario) throws -> LoomTestScreen) -> [Result] {
        var results: [LoomTestReport.Result] = []
        for test in cases {
            var line = test.line
            var scenario = selected
            do {
                var steps = test.steps[...]
                if let first = steps.first, LoomScenario.testSetupCommands.contains(first.name) {
                    line = first.line
                    let args = try FixtureArgs(first)
                    scenario = try args.string(0)
                    try args.validate(unary: true)
                    steps.removeFirst()
                }
                let screen = try open(scenarios.resolve(scenario))
                try screen.playScenario()
                for step in steps {
                    line = step.line
                    try screen.execute(step)
                }
                results.append(.init(file: file, name: test.name, scenario: scenario, line: line, error: nil))
            } catch {
                results.append(.init(file: file, name: test.name, scenario: scenario, line: line, error: String(describing: error)))
            }
        }
        return results
    }

    public var summary: String {
        let failures = tests.compactMap { test in test.error.map { "\(test.file):\(test.line) \(test.name): \($0)" } }
        return (["\(passed) passed, \(failed) failed"] + failures).joined(separator: "\n")
    }
}
