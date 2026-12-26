import Foundation
import LoomCompiler
import LoomCore
import LoomUI

public struct LoomDeveloperCommand {
    public typealias Result = LoomPortableCommandLine.CommandOutcome

    public static let commands: Set<String> = ["task", "contract-test", "previews", "ast", "record", "graph", "budget", "bench", "validate", "query", "diff", "new", "check", "test", "shot", "tree", "profile", "run", "find", "docs", "help", "--help", "-h"]
    public static func usage(_ program: String = "loomc") -> String {
        LoomPortableCommandLine.usage(command: program) + """
          \(program) test <file|dir|screen> [--filter text] [--scenario name]
          \(program) shot <screen> [--scenario name] [--dark] [--rtl] <out.png>
          \(program) shot <screen> --all <dir> [--rtl]  every scenario of the mock file, light and dark, into <dir>
          \(program) task <screen> "<goal>" <budget> [--tokens n] [--element id] [--variants JSON]   dry run
          \(program) previews <screen|@Contract> '<JSON variants>' <out.png>
          \(program) record <screen> [--scenario name] [--width points] [--step n] [--element id] [--anonymize true]
          \(program) budget <screen> [--scenario name]
          \(program) bench <screen[@scenario]|dir>... [--runs n] [--fixture file.mock.json] [--snapshots dir] [--output report.json]   opens, settles, updates and scrolls each screen; needs LOOM_BENCH=1
          \(program) validate <screen> [--width n] [--inset n]
          \(program) query <screen> "kind=text and truncated" [--tokens n]
          \(program) tree <screen> [--scenario name]   [--element id] [--question why] [--width points] [--tokens n]
          \(program) profile <screen> [--scenario name]
          \(program) run <screen> [--scenario name] --journal <out.json>
        Every command accepts --json and --repo <path>. check --fix writes the repairs a check is certain about, --dry-run only shows them.
        Check, test, shot, tree, profile and run accept repeatable --library <manifest.json>, --profile <dir> (a host profile written by
        loomc export-profile) and --trust <untrusted|user|app> (default app; plugins and widgets are checked at the trust their host gives them).
        """
    }

    private let currentDirectory: URL
    public let program: String

    public init(currentDirectory: URL = URL(fileURLWithPath: FileManager.default.currentDirectoryPath), program: String = "loomc") {
        self.currentDirectory = currentDirectory.standardizedFileURL
        self.program = program
    }

    public func run(_ input: [String]) -> Result {
        do {
            return try dispatch(input)
        } catch {
            let message = String(describing: error)
            return Result(ok: false, message: message, payload: ["error": message], isStderr: true)
        }
    }

    private func dispatch(_ arguments: [String]) throws -> Result {
        let input = arguments.filter { $0 != "--json" }
        guard let command = input.first, !["help", "--help", "-h"].contains(command) else {
            let usage = Self.usage(program)
            return Result(ok: true, message: usage, payload: ["usage": usage])
        }
        let tail = Array(input.dropFirst())
        if let outcome = try LoomPortableCommandLine.runShared(
            command,
            arguments: tail,
            host: .current,
            command: program,
            currentDirectory: currentDirectory
        ) {
            return outcome
        }
        let optionsByCommand: [String: Set<String>] = [
            "task": ["--tokens", "--element", "--variants"],
            "previews": [],
            "record": ["--step", "--scenario", "--width", "--element", "--anonymize"],
            "budget": ["--scenario", "--profile", "--prelude", "--library"],
            "bench": ["--runs", "--fixture", "--snapshots", "--output", "--library", "--profile", "--prelude", "--trust"],
            "validate": ["--inset", "--scenario", "--width", "--profile", "--prelude", "--library"],
            "query": ["--tokens", "--scenario", "--width", "--profile", "--prelude", "--library"],
            "test": ["--filter", "--scenario", "--library", "--profile", "--prelude", "--trust"],
            "shot": ["--scenario", "--all", "--library", "--profile", "--prelude", "--trust"],
            "tree": ["--element", "--question", "--tokens", "--width", "--scenario", "--library", "--profile", "--prelude", "--trust"],
            "profile": ["--scenario", "--library", "--profile", "--prelude", "--trust", "--top"],
            "run": ["--scenario", "--journal", "--library", "--profile", "--prelude", "--trust"],
        ]
        guard let allowed = optionsByCommand[command] else { throw LoomToolError("unknown command \(command). Run \(program) help.") }
        let parsed = try LoomPortableCommandLine.parseSubcommand(
            command,
            arguments: tail,
            allowed: allowed.union(["--repo"]),
            flags: command == "shot" ? ["--dark", "--rtl"] : [],
            command: program
        )
        let env = try LoomPortableCommandLine.resolveEnvironment(parsed, host: .current, currentDirectory: currentDirectory)
        let positionals = parsed.positionals
        let values = parsed.values
        let dark = parsed.flags.contains("--dark")
        let rightToLeft = parsed.flags.contains("--rtl")
        lazy var tools = LoomDeveloperTools(root: env.root, libraries: env.libraries, profile: env.profile, trust: env.trust)
        let scenario = values["--scenario"]
        func number(_ name: String) throws -> Double? {
            try values[name].map { value in
                guard let number = Double(value) else { throw LoomToolError("\(name) takes a number") }
                return number
            }
        }
        func integer(_ name: String) throws -> Int? {
            try values[name].map { value in
                guard let number = Int(value) else { throw LoomToolError("\(name) takes an integer") }
                return number
            }
        }
        func result(_ message: String, _ payload: [String: Any], ok: Bool = true) -> Result {
            Result(ok: ok, message: message, payload: payload)
        }
        func require(_ count: ClosedRange<Int>) throws {
            guard count.contains(positionals.count) else { throw LoomToolError("wrong number of arguments for \(program) \(command). Run \(program) help.") }
        }
        func screen(_ value: String) throws -> URL {
            try LoomPortableCheck.resolveScreen(value, root: env.root, currentDirectory: currentDirectory)
        }
        switch command {
        case "test":
            try require(1...1)
            let report = try tools.test(screen(positionals[0]), filter: values["--filter"], scenario: scenario)
            return result(report.summary, try object(report), ok: report.failed == 0)
        case "shot":
            if let allDir = values["--all"] {
                try require(1...1)
                guard scenario == nil, !dark else { throw LoomToolError("--all renders every scenario in both themes; leave out --scenario and --dark") }
                return try runShotAll(try screen(positionals[0]), folder: local(allDir), rightToLeft: rightToLeft, tools: tools)
            }
            try require(2...2)
            let output = local(positionals[1])
            let report = try tools.shotSummary(screen(positionals[0]), scenario: scenario, dark: dark, rightToLeft: rightToLeft, to: output)
            return result("Rendered \(output.path) (\(report.width)×\(report.height), scenario \(report.scenario), theme \(report.theme))", report.dictionary)
        case "previews":
            try require(3...3)
            let key = positionals[0]
            let component = key.hasPrefix("@") ? String(key.dropFirst()) : nil
            guard let variants = try JSONSerialization.jsonObject(with: Data(positionals[1].utf8)) as? [[String: Any]] else { throw LoomToolError("Expected a JSON variant array") }
            let output = local(positionals[2])
            guard output.pathExtension == "png" else { throw LoomToolError("Use a PNG destination") }
            let report = try tools.previews(component == nil ? screen(key) : nil, component: component, variants: variants, output: output)
            return result(LoomPortableCommandLine.jsonString(report), report)
        case "task":
            try require(3...3)
            guard let attempts = Int(positionals[2]), let tokens = Int(values["--tokens"] ?? "4000") else { throw LoomToolError("Expected numeric budgets") }
            let file = try screen(positionals[0])
            let id = file.deletingPathExtension().lastPathComponent
            var args: [String: Any] = ["screen": id, "goal": positionals[1], "budget": attempts, "tokens": tokens, "dry_run": true]
            args["element"] = values["--element"]
            if let variants = values["--variants"] {
                args["variants"] = try JSONDecoder().decode([[String: [[String: String]]]].self, from: Data(variants.utf8))
            }
            let scratch = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            try FileManager.default.createDirectory(at: scratch, withIntermediateDirectories: false)
            defer { try? FileManager.default.removeItem(at: scratch) }
            var context = tools.context(for: LoomScenario())
            context.libraries = tools.registry
            var night = LoomScenario()
            night.theme = "dark"
            let themes = [("light", context.theme), ("dark", tools.context(for: night).theme)]
            let host = LoomDirectoryHost(bundled: { [id: file] }, overrides: scratch, renderDirectory: scratch, prelude: env.profile.prelude,
                                         context: { context }, themes: { themes }, grantsAppAccess: true)
            let report = LoomAgentTools(host: host).call("loom_task", args)
            let success = ["satisfied", "success"].contains(report["stop"] as? String ?? "")
            return result(LoomPortableCommandLine.jsonString(report), report, ok: success)
        case "record":
            try require(1...1)
            guard let anonymize = Bool(values["--anonymize"] ?? "false") else { throw LoomToolError("--anonymize takes true or false") }
            let report = try tools.record(screen(positionals[0]), scenario: scenario, width: number("--width"), step: integer("--step") ?? -1, element: values["--element"], anonymize: anonymize)
            return result(LoomPortableCommandLine.jsonString(report), report)
        case "budget":
            try require(1...1)
            let report = try tools.budget(screen(positionals[0]), scenario: scenario)
            return result(LoomPortableCommandLine.jsonString(report), report, ok: report["passed"] as? Bool == true)
        case "bench":
            guard !positionals.isEmpty, let runs = Int(values["--runs"] ?? "5"), runs > 0 else { throw LoomToolError("bench takes screens or folders and a positive --runs") }
            let screens = try positionals.flatMap { name -> [(file: URL, scenario: String?)] in
                let parts = name.split(separator: "@", maxSplits: 1).map(String.init)
                let file = try screen(parts[0])
                let folder = try file.resourceValues(forKeys: [.isDirectoryKey]).isDirectory == true
                return folder ? LoomDeveloperTools.benchScreens(in: file).map { ($0, nil) } : [(file, parts.count > 1 ? parts[1] : nil)]
            }
            let report = try tools.bench(screens, fixture: values["--fixture"].map(local), runs: runs, snapshots: values["--snapshots"].map(local))
            if let output = values["--output"] {
                let encoder = JSONEncoder()
                encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
                try encoder.encode(report).write(to: local(output), options: .atomic)
            }
            let failures = report.failed.keys.sorted().map { "\($0): \(report.failed[$0] ?? "")" }
            return result((["\(report.screens.count) screens, \(report.failed.count) failed"] + failures).joined(separator: "\n"), values["--output"] == nil ? try object(report) : ["screens": report.screens.count, "failed": report.failed])
        case "validate":
            try require(1...1)
            let issues = try tools.validateLayout(screen(positionals[0]), scenario: scenario, width: number("--width"), inset: number("--inset") ?? 0)
            return result(LoomPortableCommandLine.jsonString(issues), ["findings": issues])
        case "query":
            try require(2...2)
            let rows = try tools.tree(screen(positionals[0]), scenario: scenario, width: number("--width"), analysis: true)
            let payload = try LoomElementIndex(rows).query(positionals[1], tokens: integer("--tokens") ?? 2000)
            return result(LoomPortableCommandLine.jsonString(payload), payload)
        case "tree":
            try require(1...1)
            let elements = try tools.tree(screen(positionals[0]), scenario: scenario, element: values["--element"], question: values["--question"], tokens: integer("--tokens"), width: number("--width"))
            if values["--question"] != nil {
                return result(LoomPortableCommandLine.jsonString(elements), ["elements": elements])
            }
            return result(LoomDeveloperTools.describeTree(elements), ["elements": elements])
        case "profile":
            try require(1...1)
            let report = try tools.profile(screen(positionals[0]), scenario: scenario)
            let top = try values["--top"].map { value in
                guard let count = Int(value), count > 0 else { throw LoomToolError("--top takes a positive number") }
                return count
            } ?? 15
            return result(report.summary(top: top), try object(report))
        case "run":
            try require(1...1)
            guard let path = values["--journal"] else { throw LoomToolError("\(program) run requires --journal <out.json>") }
            let output = local(path)
            let journal = try tools.run(screen(positionals[0]), scenario: scenario, writing: output)
            let errors = journal.entries.filter { $0.kind == "error" }.map { entry in entry.value?.asString ?? entry.name }
            let message = (["Recorded \(journal.entries.count) entries in \(output.path)"] + errors.prefix(8)).joined(separator: "\n")
            return result(message, ["journal": output.path, "entries": journal.entries.count, "errors": errors])
        default:
            throw LoomToolError("unknown command \(command)")
        }
    }

    private func object<T: Encodable>(_ value: T) throws -> [String: Any] {
        guard let object = try JSONSerialization.jsonObject(with: JSONEncoder().encode(value)) as? [String: Any] else {
            throw LoomToolError("invalid report")
        }
        return object
    }

    private func local(_ path: String) -> URL {
        URL(fileURLWithPath: path, relativeTo: currentDirectory).standardizedFileURL
    }

    private func runShotAll(_ file: URL, folder: URL, rightToLeft: Bool, tools: LoomDeveloperTools) throws -> Result {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let stem = file.deletingPathExtension().lastPathComponent
        let caseSensitive = (try? folder.resourceValues(forKeys: [.volumeSupportsCaseSensitiveNamesKey]))?.volumeSupportsCaseSensitiveNames != false
        let locale = Locale(identifier: "en_US_POSIX")
        let scenarios = try LoomScenarioFile.load(beside: file)
        var outputs: [(name: String, scenario: LoomScenario, dark: Bool, url: URL)] = []
        var owners: [String: String] = [:]
        for name in scenarios.names {
            var scenario = try scenarios.resolve(name)
            if rightToLeft { scenario.direction = "rtl" }
            for dark in scenario.theme == nil ? [false, true] : [false] {
                let output = folder.appendingPathComponent("\(stem)-\(name)\(dark ? "-dark" : "")\(rightToLeft ? "-rtl" : "").png")
                let path = output.standardizedFileURL.path
                let key = caseSensitive ? path : path.folding(options: [.caseInsensitive], locale: locale)
                let owner = "scenario \(String(reflecting: name)) (\(dark ? "dark" : scenario.theme ?? "light"))"
                if let previous = owners.updateValue(owner, forKey: key) {
                    throw LoomToolError("shot --all would write \(output.lastPathComponent) for both \(previous) and \(owner). Rename one of the scenarios.")
                }
                outputs.append((name, scenario, dark, output))
            }
        }
        let document = try tools.compile(file)
        let written = try outputs.map { output in
            _ = try tools.shotSummary(document, scenario: output.scenario, name: output.name, dark: output.dark, to: output.url)
            return output.url.path
        }
        return Result(ok: true,
                      message: "Rendered \(written.count) shots into \(folder.path):\n" + written.map { "  " + ($0 as NSString).lastPathComponent }.joined(separator: "\n"),
                      payload: ["png": written])
    }
}
