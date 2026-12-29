#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#elseif canImport(Musl)
import Musl
#elseif canImport(ucrt)
import ucrt
#endif
import Foundation
import LoomCompiler
import LoomCore
import LoomUI

public struct LoomPortableCommandLine {
    public struct Result: Equatable, Decodable {
        public let exitCode: Int32
        public let stdout: String
        public let stderr: String

        public init(exitCode: Int32, stdout: String = "", stderr: String = "") {
            self.exitCode = exitCode
            self.stdout = stdout
            self.stderr = stderr
        }
    }

    package struct ParsedArguments: Decodable {
        let wantsJSON: Bool
        let usage: Bool
        package let positionals: [String]
        package let values: [String: String]
        let libraries: [String]
        package let flags: Set<String>
    }

    package struct ResolvedEnvironment {
        package let profile: LoomHostProfile
        package let libraries: [LoomLibrary]
        package let trust: LoomTrust
        package let root: URL?

        var theme: LoomThemeVocabulary? { LoomDeveloperTools.themeVocabulary(root: root, profile: profile) }
    }

    public struct CommandOutcome {
        public let ok: Bool
        public let message: String
        public let payload: [String: Any]
        package let exitCode: Int32
        package let plainOutput: String?
        package let isStderr: Bool

        package init(ok: Bool = true, message: String, payload: [String: Any], exitCode: Int32? = nil, plainOutput: String? = nil, isStderr: Bool = false) {
            self.ok = ok
            self.message = message
            self.payload = payload
            self.exitCode = exitCode ?? (ok ? 0 : 1)
            self.plainOutput = plainOutput
            self.isStderr = isStderr
        }
    }

    public static let noPreludeText = "No host profile is loaded, so there are no prelude components. The built-in views are listed in `loomc docs reference`. A host's prelude comes with its profile: pass `--profile <dir>`, a folder written by `loomc export-profile`, or use the host's own loomc.\n"

    public static func usage(command: String = "loomc", preludeFlags: [String] = ["--host-prelude"]) -> String {
        LoomToolRequest.usage(command, preludeFlags, developer: false)
    }

    public static func option(_ name: String, in args: [String]) -> String? {
        args.firstIndex(of: name).flatMap { $0 + 1 < args.count ? args[$0 + 1] : nil }
    }

    public static func options(_ name: String, in args: [String]) -> [String] {
        args.indices.compactMap { args[$0] == name && $0 + 1 < args.count ? args[$0 + 1] : nil }
    }

    public static func docsWords(in args: [String]) -> [String] {
        let valueOptions = ["--repo", "--overrides", "--out", "--profile", "--prelude", "--library"]
        return args.indices.dropFirst(2).filter { !args[$0].hasPrefix("--") && !valueOptions.contains(args[$0 - 1]) }.map { args[$0] }
    }

    private static func resolvePath(_ raw: String, relativeTo directory: URL) -> URL {
        URL(fileURLWithPath: raw, relativeTo: directory)
    }

    private static func mergedProfile(base: LoomHostProfile, prelude: String?, declared: [LoomLibrary] = []) -> LoomHostProfile {
        var merged = LoomHostProfile(
            name: base.name,
            prelude: { prelude },
            preludeDocs: { base.preludeDocs },
            docs: base.docs,
            libraries: { LoomPortableCheck.buildRegistry(profile: base, libraries: declared) },
            tooling: base.tooling,
            iconTable: base.iconTable
        )
        merged.contractNames = base.contractNames
        merged.previewContracts = base.previewContracts
        merged.referencePrelude = base.referencePrelude
        return merged
    }

    public static func applyProfileOptions(args: [String], base: LoomHostProfile, preludeFlags: [String] = ["--host-prelude"], currentDirectory: URL = URL(fileURLWithPath: FileManager.default.currentDirectoryPath, isDirectory: true)) throws -> (profile: LoomHostProfile, usesPrelude: Bool) {
        let directory = option("--profile", in: args), preludeFile = option("--prelude", in: args), manifests = options("--library", in: args)
        let (profile, libraries) = try loadProfile(base, directory: directory, prelude: preludeFile, manifests: manifests, in: currentDirectory)
        return (libraries.isEmpty ? profile : mergedProfile(base: profile, prelude: profile.prelude, declared: libraries),
                directory != nil || preludeFile != nil || !manifests.isEmpty || preludeFlags.contains(where: args.contains))
    }

    private static func loadProfile(_ base: LoomHostProfile, directory: String?, prelude: String?, manifests: [String], in currentDirectory: URL) throws -> (LoomHostProfile, [LoomLibrary]) {
        func load<Value>(_ path: String, _ body: (URL) throws -> Value) throws -> Value {
            do { return try body(resolvePath(path, relativeTo: currentDirectory)) } catch { throw LoomToolError("\(path): \(error)") }
        }
        var profile = try directory.map { try load($0, LoomHostProfileFile.load).with(tooling: base.tooling) } ?? base
        if let prelude {
            guard let text = try? String(contentsOf: resolvePath(prelude, relativeTo: currentDirectory), encoding: .utf8) else { throw LoomToolError("\(prelude): cannot read the prelude") }
            profile = mergedProfile(base: profile, prelude: text)
        }
        return (profile, try manifests.map { try load($0, LoomLibraryManifest.load) })
    }

    public static func exportProfile(to directory: String, profile: LoomHostProfile, currentDirectory: URL = URL(fileURLWithPath: FileManager.default.currentDirectoryPath, isDirectory: true)) -> Result {
        do {
            try LoomHostProfileFile.write(profile, to: resolvePath(directory, relativeTo: currentDirectory))
            return Result(exitCode: 0, stdout: "\(directory): \(profile.name) profile\n")
        } catch {
            return Result(exitCode: 1, stderr: "\(directory): \(error)\n")
        }
    }

    package static func docsOutcome(topic: String?, profile: LoomHostProfile, repositoryRoot: URL?, components: String? = nil, vocabulary: LoomDocs.HostVocabulary = LoomDocs.HostVocabulary(), libraries: LoomLibraries? = nil, extraLibraries: [LoomLibrary] = []) throws -> CommandOutcome {
        let previousProfile = LoomHostProfile.current
        let previousRoot = LoomDocs.repositoryRoot
        LoomHostProfile.current = profile
        LoomDocs.repositoryRoot = repositoryRoot
        defer {
            LoomHostProfile.current = previousProfile
            LoomDocs.repositoryRoot = previousRoot
        }
        let cliText = repositoryRoot.flatMap { root in profile.tooling.cliGuidePaths.lazy.compactMap { try? String(contentsOf: root.appendingPathComponent($0), encoding: .utf8) }.first }
        let topics = LoomDocs.topics + (cliText == nil ? [] : ["cli"])
        guard let topic, !topic.isEmpty else {
            return CommandOutcome(message: topics.joined(separator: "\n"), payload: ["topics": topics], plainOutput: "topics: \(topics.joined(separator: ", "))\n")
        }
        if topic == "cli", let cliText {
            return CommandOutcome(message: cliText, payload: ["topic": topic, "text": cliText])
        }
        let activeLibraries = libraries ?? LoomPortableCheck.buildRegistry(profile: profile, libraries: extraLibraries)
        let topicText: (String) -> String? = { name in
            LoomDocs.text(name, prelude: profile.prelude, components: name == "reference" ? components : nil, host: vocabulary, libraries: activeLibraries)
        }
        let whole = topicText(topic) ?? (topic == "prelude" ? noPreludeText : nil)
        let resolved = whole.map { LoomDocs.bounded(topic, $0) } ?? LoomDocs.lookup(topic, generatedTopic: topicText)
        guard let text = resolved else {
            throw LoomToolError("nothing named \(topic) in the docs; \"search \(topic)\" finds lines that mention it. Topics: \(topics.joined(separator: ", ")); also a view, modifier or function name, \"<topic> <heading>\" or \"search <words>\"")
        }
        return CommandOutcome(message: text, payload: ["topic": topic, "text": text])
    }

    public static func lookupDocs(topic: String?, profile: LoomHostProfile, repositoryRoot: URL?, components: String? = nil, vocabulary: LoomDocs.HostVocabulary = LoomDocs.HostVocabulary(), libraries: LoomLibraries? = nil, wantsJSON: Bool = false) -> Result {
        do {
            return format(try docsOutcome(topic: topic, profile: profile, repositoryRoot: repositoryRoot, components: components, vocabulary: vocabulary, libraries: libraries), wantsJSON: wantsJSON)
        } catch {
            return failureResult(error, wantsJSON: wantsJSON)
        }
    }

    public static func compileDocument(args: [String], profile: LoomHostProfile, usesPrelude: Bool, theme: LoomThemeVocabulary? = nil, currentDirectory: URL = URL(fileURLWithPath: FileManager.default.currentDirectoryPath, isDirectory: true)) -> Result {
        do {
            let request = try LoomToolRequest.environment(usesPrelude ? profile.libraries() : .standard, prelude: usesPrelude ? profile.prelude : nil)
            let data = try LoomToolRequest.run("compile", request.merging(["arguments": Array(args.dropFirst()), "directory": currentDirectory.path]) { _, new in new })
            return try JSONDecoder().decode(Result.self, from: data)
        } catch {
            return Result(exitCode: 1, stderr: "\(error)\n")
        }
    }

    private static let macOnlyCommands: [String: String] = [
        "test": "--test", "shot": "--shot", "tree": "--inspect, or --shot with --tree", "query": "--query", "validate": "--validate",
        "run": "--journal", "profile": "--profile", "budget": "--budget", "record": "--record", "previews": "--previews",
        "task": "", "bench": ""
    ]

    private static func isFile(_ url: URL) -> Bool {
        var directory: ObjCBool = false
        return FileManager.default.fileExists(atPath: url.path, isDirectory: &directory) && !directory.boolValue
    }

    public static func run(_ arguments: [String], host: LoomHostProfile = .current, command: String = "loomc", preludeFlags: [String] = ["--host-prelude"], currentDirectory: URL = URL(fileURLWithPath: FileManager.default.currentDirectoryPath, isDirectory: true)) -> Result {
        guard arguments.count >= 2 else {
            return Result(exitCode: 2, stderr: usage(command: command, preludeFlags: preludeFlags))
        }
        let subcommand = arguments[1]
        if let option = macOnlyCommands[subcommand], !isFile(resolvePath(subcommand, relativeTo: currentDirectory)) {
            let desktop = option.isEmpty ? "" : ". On Linux and Windows use LoomDesktop \(option) from Devkit/desktop"
            return failureResult(LoomToolError("\(command) \(subcommand) is only in the macOS \(command)\(desktop)"), wantsJSON: arguments.contains("--json"), exitCode: 2)
        }
        let tail = Array(arguments.dropFirst(2))
        let wantsJSON = arguments.contains("--json")
        if ["help", "--help", "-h"].contains(subcommand) {
            return Result(exitCode: 0, stdout: usage(command: command, preludeFlags: preludeFlags))
        }
        do {
            if let outcome = try runShared(subcommand, arguments: tail, host: host, command: command, preludeFlags: preludeFlags, currentDirectory: currentDirectory, usageOnBadNewArgs: !wantsJSON) {
                return format(outcome, wantsJSON: wantsJSON)
            }
        } catch {
            return failureResult(error, wantsJSON: wantsJSON)
        }
        switch subcommand {
        case "tools", "tool":
            return runTool(subcommand, tail, host: host, command: command, preludeFlags: preludeFlags, currentDirectory: currentDirectory)
        case "export-profile":
            guard arguments.count >= 3, !arguments[2].hasPrefix("-") else {
                return Result(exitCode: 2, stderr: usage(command: command, preludeFlags: preludeFlags))
            }
            do {
                let selection = try applyProfileOptions(args: arguments, base: host, preludeFlags: preludeFlags, currentDirectory: currentDirectory)
                return exportProfile(to: arguments[2], profile: selection.profile, currentDirectory: currentDirectory)
            } catch {
                return Result(exitCode: 1, stderr: "\(error)\n")
            }
        default:
            do {
                let selection = try applyProfileOptions(args: arguments, base: host, preludeFlags: preludeFlags, currentDirectory: currentDirectory)
                let previous = LoomHostProfile.current
                LoomHostProfile.current = selection.profile
                defer { LoomHostProfile.current = previous }
                let root = option("--repo", in: arguments).map { resolvePath($0, relativeTo: currentDirectory) } ?? selection.profile.tooling.repositoryRoot(from: currentDirectory, levels: 8)
                let theme = LoomDeveloperTools.themeVocabulary(root: root, profile: selection.profile)
                return compileDocument(args: arguments, profile: selection.profile, usesPrelude: selection.usesPrelude, theme: theme, currentDirectory: currentDirectory)
            } catch {
                return Result(exitCode: 1, stderr: "\(error)\n")
            }
        }
    }

    package static func parseSubcommand(
        _ subcommand: String,
        arguments: [String],
        allowed: Set<String>? = nil,
        flags: Set<String> = [],
        command: String,
        usage: Bool = false
    ) throws -> ParsedArguments {
        var fields: [String: Any] = ["command": subcommand, "program": command, "arguments": arguments, "flags": Array(flags), "usage": usage]
        fields["allowed"] = allowed.map(Array.init)
        return try JSONDecoder().decode(ParsedArguments.self, from: LoomToolRequest.run("arguments", fields))
    }

    package static func resolveEnvironment(
        _ parsed: ParsedArguments,
        host: LoomHostProfile,
        currentDirectory: URL
    ) throws -> ResolvedEnvironment {
        let trust = try parsed.values["--trust"].map { name in
            guard let value = LoomTrust.allCases.first(where: { $0.name == name }) else {
                throw LoomToolError("--trust takes untrusted, user or app")
            }
            return value
        } ?? .app
        let (profile, libraries) = try loadProfile(host, directory: parsed.values["--profile"], prelude: parsed.values["--prelude"], manifests: parsed.libraries, in: currentDirectory)
        let root = parsed.values["--repo"].map { resolvePath($0, relativeTo: currentDirectory).standardizedFile }
            ?? profile.tooling.repositoryRoot(from: currentDirectory)
        return ResolvedEnvironment(profile: profile, libraries: libraries, trust: trust, root: root)
    }

    package static let sharedCommands: Set<String> = ["new", "check", "contract-test", "graph", "diff", "find", "ast", "docs"]

    package static func runShared(
        _ subcommand: String,
        arguments: [String],
        host: LoomHostProfile = .current,
        command: String = "loomc",
        preludeFlags: [String] = ["--host-prelude"],
        currentDirectory: URL,
        usageOnBadNewArgs: Bool = false
    ) throws -> CommandOutcome? {
        guard sharedCommands.contains(subcommand) else { return nil }
        let parsed = try parseSubcommand(subcommand, arguments: arguments, flags: subcommand == "docs" ? Set(preludeFlags) : [],
                                          command: command, usage: usageOnBadNewArgs)
        switch subcommand {
        case "new":
            if parsed.usage {
                return CommandOutcome(ok: false, message: "Usage: \(command) new <screen|component|plugin> [path] [--json]\n", payload: [:], exitCode: 2, isStderr: true)
            }
            let paths = try LoomScaffold.create(kind: parsed.positionals[0], path: parsed.positionals.dropFirst().first, in: currentDirectory)
            let folder = paths[0].deletingLastPathComponent()
            let shown = folder.standardizedFile.path == currentDirectory.standardizedFile.path ? paths.map(\.lastPathComponent) : paths.map(\.path)
            return CommandOutcome(message: "Created \(shown.joined(separator: ", "))", payload: ["files": paths.map(\.path)])
        case "check":
            let env = try resolveEnvironment(parsed, host: host, currentDirectory: currentDirectory)
            let path = try parsed.positionals.first.map { try LoomPortableCheck.resolveScreen($0, root: env.root, currentDirectory: currentDirectory) }
            let report = try LoomPortableCheck.check(path: path, root: env.root, currentDirectory: currentDirectory, profile: env.profile, libraries: env.libraries, trust: env.trust, theme: env.theme, fix: parsed.flags.contains("--fix"), dryRun: parsed.flags.contains("--dry-run"))
            return CommandOutcome(ok: report.ok, message: report.message, payload: report.payload)
        case "contract-test":
            let env = try resolveEnvironment(parsed, host: host, currentDirectory: currentDirectory)
            var catalog = try parsed.values["--contracts"].map { try LoomHostProfileFile.loadContracts(resolvePath($0, relativeTo: currentDirectory)) } ?? env.profile.previewContracts
            if let name = parsed.positionals.first {
                guard let contract = catalog[name] else { throw LoomToolError("Unknown component \(name)") }
                catalog = [name: contract]
            }
            let reference = try parsed.values["--reference"].map { try String(contentsOf: resolvePath($0, relativeTo: currentDirectory), encoding: .utf8) } ?? env.profile.referencePrelude?()
            let report = try LoomContractTests.run(catalog, prelude: env.profile.prelude ?? "", reference: reference)
            return CommandOutcome(ok: report["passed"] as? Bool == true, message: jsonString(report), payload: report)
        case "graph":
            guard let limit = Int(parsed.values["--limit"] ?? "80") else { throw LoomToolError("--limit takes an integer") }
            guard let offset = Int(parsed.values["--offset"] ?? "0") else { throw LoomToolError("--offset takes an integer") }
            let env = try resolveEnvironment(parsed, host: host, currentDirectory: currentDirectory)
            guard let root = env.root else { throw LoomToolError("A project root is required") }
            let graph = try LoomProjectGraph.graph(parsed.positionals[0], root: root, profile: env.profile, libraries: env.libraries, trust: env.trust, theme: env.theme, limit: limit, offset: offset)
            return CommandOutcome(message: jsonString(graph), payload: graph)
        case "diff":
            let paths = parsed.positionals.map { resolvePath($0, relativeTo: currentDirectory).standardizedFile.path }
            let data = try LoomToolRequest.run("diff", ["paths": paths, "points": parsed.values["--points"] ?? "0", "color": parsed.values["--color"] ?? "0"])
            let changes = try JSONSerialization.jsonObject(with: data)
            return CommandOutcome(message: jsonString(changes), payload: ["changes": changes])
        case "find":
            let env = try resolveEnvironment(parsed, host: host, currentDirectory: currentDirectory)
            guard !parsed.positionals.isEmpty, let root = env.root else { throw LoomToolError("\(command) find requires visible text and a repository") }
            let strings = env.profile.tooling.stringsPath.map { LoomPortableCheck.loadStrings(root.appendingPathComponent($0)) } ?? [:]
            let data = try LoomToolRequest.run("find", ["directory": root.path, "query": parsed.positionals.joined(separator: " "),
                                                        "strings": strings, "sources": env.profile.tooling.hostSourceDirectories])
            guard let report = try JSONSerialization.jsonObject(with: data) as? [String: Any], let ok = report["ok"] as? Bool,
                  let message = report["message"] as? String, let matches = report["matches"] else { throw LoomToolError("Invalid search report") }
            return CommandOutcome(ok: ok, message: message, payload: ["matches": matches])
        case "ast":
            let env = try resolveEnvironment(parsed, host: host, currentDirectory: currentDirectory)
            let file = try LoomPortableCheck.resolveScreen(parsed.positionals[0], root: env.root, currentDirectory: currentDirectory)
            let edits = try JSONDecoder().decode([[String: String]].self, from: Data(parsed.positionals[1].utf8))
            let output = parsed.values["--output"].map { resolvePath($0, relativeTo: currentDirectory).standardizedFile }
            let edited = try LoomPortableAST.edit(file: file, edits: edits, output: output, profile: env.profile, libraries: env.libraries, trust: env.trust, theme: env.theme)
            return CommandOutcome(message: edited.diff, payload: ["diff": edited.diff, "source": edited.source])
        case "docs":
            let env = try resolveEnvironment(parsed, host: host, currentDirectory: currentDirectory)
            let topic = parsed.positionals.isEmpty ? nil : parsed.positionals.joined(separator: " ")
            return try docsOutcome(topic: topic, profile: env.profile, repositoryRoot: env.root, extraLibraries: env.libraries)
        default:
            return nil
        }
    }

    package static func jsonString(_ object: Any) -> String {
        let data = (try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])) ?? Data()
        return String(decoding: data, as: UTF8.self)
    }

    package static func format(_ outcome: CommandOutcome, wantsJSON: Bool) -> Result {
        if wantsJSON {
            return Result(exitCode: outcome.exitCode, stdout: jsonString(outcome.payload.merging(["ok": outcome.ok]) { _, ok in ok }) + "\n")
        }
        let text = outcome.plainOutput ?? outcome.message
        let formatted = text.isEmpty || text.hasSuffix("\n") ? text : text + "\n"
        return outcome.isStderr ? Result(exitCode: outcome.exitCode, stderr: formatted) : Result(exitCode: outcome.exitCode, stdout: formatted)
    }

    private static func failureResult(_ error: Error, wantsJSON: Bool, exitCode: Int32 = 1) -> Result {
        let message = String(describing: error)
        if wantsJSON {
            return Result(exitCode: exitCode, stdout: jsonString(["ok": false, "error": message]) + "\n")
        }
        return Result(exitCode: exitCode, stderr: message + "\n")
    }

    private static func runTool(_ subcommand: String, _ arguments: [String], host: LoomHostProfile, command: String, preludeFlags: [String], currentDirectory: URL) -> Result {
        do {
            let parsed = try parseSubcommand(subcommand, arguments: arguments, command: command)
            if parsed.usage {
                return Result(exitCode: 2, stderr: usage(command: command, preludeFlags: preludeFlags))
            }
            let env = try resolveEnvironment(parsed, host: host, currentDirectory: currentDirectory)
            let previous = (LoomHostProfile.current, LoomCompilation.compile, LoomCompilation.compileWithModules)
            defer { (LoomHostProfile.current, LoomCompilation.compile, LoomCompilation.compileWithModules) = previous }
            LoomHostProfile.current = mergedProfile(base: env.profile, prelude: env.profile.prelude, declared: env.libraries)
            guard let name = parsed.positionals.first else {
                return Result(exitCode: 0, stdout: LoomEditingTools.schemas + "\n")
            }
            LoomCompilation.useCompiler { _ in nil }
            let overrides = parsed.values["--overrides"].map { resolvePath($0, relativeTo: currentDirectory) }
                ?? FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("Loom Screens")
            let editor = LoomEditingDirectoryHost(overrides: overrides, root: env.root, profile: env.profile, libraries: env.libraries)
            let output = LoomEditingTools(editing: editor).callJSON(name, parsed.positionals.dropFirst().first ?? "{}")
            return Result(exitCode: output.contains("\"ok\" : true") ? 0 : 1, stdout: output + "\n")
        } catch {
            return failureResult(error, wantsJSON: false)
        }
    }

    public static func exitWith(_ result: Result) -> Never {
        if !result.stderr.isEmpty {
            FileHandle.standardError.write(Data(result.stderr.utf8))
        }
        if !result.stdout.isEmpty {
            FileHandle.standardOutput.write(Data(result.stdout.utf8))
        }
        exit(result.exitCode)
    }

    public static func main(_ arguments: [String] = CommandLine.arguments, host: LoomHostProfile = .current, command: String = "loomc", preludeFlags: [String] = ["--host-prelude"]) -> Never {
        exitWith(run(arguments, host: host, command: command, preludeFlags: preludeFlags))
    }
}
