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
    public struct Result: Equatable {
        public let exitCode: Int32
        public let stdout: String
        public let stderr: String

        public init(exitCode: Int32, stdout: String = "", stderr: String = "") {
            self.exitCode = exitCode
            self.stdout = stdout
            self.stderr = stderr
        }
    }

    package struct ParsedArguments {
        let wantsJSON: Bool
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
        let flags = preludeFlags.map { "[\($0)]" }.joined(separator: " ")
        return """
        usage:
          \(command) input.loom [-o output.loomb] \(flags) [--profile <dir>] [--prelude <file.loom>] [--library <manifest.json>]... [--dump] [--skip-modules]
          \(command) check [screen|file|dir] [--fix [--dry-run]] [--repo <dir>] [--profile <dir>] [--prelude <file.loom>] [--library <manifest.json>]... [--trust untrusted|user|app] [--json]
          \(command) contract-test [component] [--profile <dir>] [--contracts <file.json>] [--prelude <file.loom>] [--reference <file.loom>] [--json]
          \(command) graph <screen|component|lib.fn> [--offset n] [--limit n] [--repo <dir>] [--profile <dir>] [--prelude <file.loom>] [--library <manifest.json>]... [--trust untrusted|user|app] [--json]
          \(command) diff <before.json> <after.json> [--points n] [--color n] [--json]
          \(command) find <visible text> [--repo <dir>] [--profile <dir>] [--json]
          \(command) ast <screen> '<JSON edit array>' [--output path] [--repo <dir>] [--profile <dir>] [--prelude <file.loom>] [--library <manifest.json>]... [--trust untrusted|user|app] [--json]
          \(command) tools [--profile <dir>] [--prelude <file.loom>] [--library <manifest.json>]...
          \(command) tool <name> ['<json args>'] [--repo <dir>] [--overrides <dir>] [--profile <dir>] [--prelude <file.loom>] [--library <manifest.json>]...
          \(command) fuzz [--seconds N] [--seed S] [--targets decoder,compiler,vm,runtime,json,regex,date,modelPayload,audioPayload,gltf,shader,spelling] [--out dir] [--repo <dir>]
          \(command) new <screen|component|plugin> [path] [--json]
          \(command) export-profile <dir> \(flags) [--profile <dir>] [--prelude <file.loom>] [--library <manifest.json>]...
          \(command) lsp [--repo <dir>] [--profile <dir>] [--prelude <file.loom>] [--library <manifest.json>]... [--trust untrusted|user|app]
          \(command) docs [topic|Name|search text|grep text|id] [--repo <dir>] [--profile <dir>] [--prelude <file.loom>] [--library <manifest.json>]... [--json]

        """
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

    private static func wouldOverwriteSource(_ input: URL, with output: URL) throws -> Bool {
        let destination = output.resolvedFile
        if input == destination { return true }
        let files = FileManager.default
        guard files.fileExists(atPath: destination.path) else { return false }
        let source = try files.attributesOfItem(atPath: input.path)
        let target = try files.attributesOfItem(atPath: destination.path)
        guard let inode = source[.systemFileNumber] as? NSNumber, inode.uint64Value != 0,
              let device = source[.systemNumber] as? NSNumber else { return false }
        return inode == (target[.systemFileNumber] as? NSNumber) && device == (target[.systemNumber] as? NSNumber)
    }

    public static func compileDocument(args: [String], profile: LoomHostProfile, usesPrelude: Bool, theme: LoomThemeVocabulary? = nil, currentDirectory: URL = URL(fileURLWithPath: FileManager.default.currentDirectoryPath, isDirectory: true)) -> Result {
        let outputFlags = args.dropFirst(2).indices.filter { args[$0] == "-o" }
        let outputArgument = outputFlags.first.flatMap { $0 + 1 < args.count ? args[$0 + 1] : nil }
        if !outputFlags.isEmpty && (outputFlags.count != 1 || outputArgument?.isEmpty != false || outputArgument?.hasPrefix("-") == true) {
            return Result(exitCode: 2, stderr: "-o requires exactly one output path\n")
        }

        let inputArgument = args[1]
        let input = resolvePath(inputArgument, relativeTo: currentDirectory).resolvedFile
        var warningsOutput = ""
        do {
            guard let source = try? String(contentsOf: input, encoding: .utf8) else {
                return Result(exitCode: 1, stderr: "\(inputArgument): cannot read the source\n")
            }
            let base = input.deletingLastPathComponent()
            let modules = LoomModules.fileResolver(root: LoomScreenBuild.moduleRoot(from: base))
            var doc: Document
            do {
                doc = try LoomCompiler.compileForBuild(
                    source,
                    prelude: usesPrelude ? try profile.prelude.map(LoomCompiler.PreparedPrelude.init) : nil,
                    libraries: usesPrelude ? profile.libraries() : nil,
                    resources: LoomSVG.fileResolver(base: base),
                    modules: modules,
                    sourceID: input.path,
                    theme: theme,
                    warnings: { warningsOutput += "\($0.file ?? inputArgument):\($0) (warning)\n" }
                )
            } catch let error as CompileError where error.isViewlessModule && args.contains("--skip-modules") {
                return Result(exitCode: 0, stdout: "\(inputArgument): module\n", stderr: warningsOutput)
            }
            try LoomShaderBuild.embedLibrary(&doc, file: inputArgument)
            let data = doc.encoded()
            do {
                _ = try Document(data: data, limits: .bundled)
            } catch {
                return Result(exitCode: 1, stderr: warningsOutput + "\(inputArgument): does not decode with the bundled limits (maxDepth \(DecodeLimits.bundled.maxDepth)): \(error)\n")
            }
            if let outputArgument {
                let output = resolvePath(outputArgument, relativeTo: currentDirectory)
                guard try !wouldOverwriteSource(input, with: output) else {
                    return Result(exitCode: 2, stderr: warningsOutput + "the output path would overwrite the input source\n")
                }
                do { try data.write(to: output) }
                catch { return Result(exitCode: 1, stderr: warningsOutput + "\(outputArgument): cannot write the output\n") }
            }
            var stdout = ""
            if args.contains("--dump") {
                stdout += "title: \(doc.title)\n"
                for (i, s) in doc.state.enumerated() { stdout += "state[\(i)] \(s.name) = \(s.initial.text)\n" }
                for (i, e) in doc.exprs.enumerated() { stdout += "expr[\(i)] deps=\(e.deps.slots) \(e.code)\n" }
                for (i, a) in doc.actions.enumerated() { stdout += "action[\(i)] \(a.ops)\n" }
                for (i, n) in doc.nodes.enumerated() { stdout += "node[\(i)] \(n.kind) children=\(n.children) props=\(n.props.map { "\($0.key)=\($0.value)" })\n" }
            }
            stdout += "\(inputArgument): \(doc.nodes.count) nodes, \(doc.exprs.count) exprs, \(doc.actions.count) actions, \(data.count) bytes\n"
            return Result(exitCode: 0, stdout: stdout, stderr: warningsOutput)
        } catch let error as CompileError {
            let excerpt = error.file == nil ? (try? String(contentsOf: input, encoding: .utf8)).flatMap { error.excerpt(in: $0) } : nil
            return Result(exitCode: 1, stderr: warningsOutput + "\(error.file ?? inputArgument):\(error)\n\(excerpt.map { $0 + "\n" } ?? "")")
        } catch {
            return Result(exitCode: 1, stderr: warningsOutput + "\(inputArgument):\(error)\n")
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
        allowed: Set<String>,
        flags: Set<String> = [],
        repeatable: Set<String> = ["--library"],
        command: String
    ) throws -> ParsedArguments {
        let wantsJSON = arguments.contains("--json")
        var positionals: [String] = []
        var values: [String: String] = [:]
        var libraries: [String] = []
        var seenFlags: Set<String> = []
        var args = arguments.filter { $0 != "--json" }[...]
        while let arg = args.popFirst() {
            if flags.contains(arg) {
                seenFlags.insert(arg)
            } else if allowed.contains(arg) {
                let isRepeatable = repeatable.contains(arg)
                guard (isRepeatable || values[arg] == nil), let value = args.popFirst(), !value.hasPrefix("--") else {
                    throw LoomToolError("\(arg) requires one value")
                }
                if arg == "--library" {
                    libraries.append(value)
                } else {
                    values[arg] = value
                }
            } else if arg.hasPrefix("-") {
                throw LoomToolError("unknown option \(arg) for \(command) \(subcommand)")
            } else {
                positionals.append(arg)
            }
        }
        return ParsedArguments(wantsJSON: wantsJSON, positionals: positionals, values: values, libraries: libraries, flags: seenFlags)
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

    package static func runShared(
        _ subcommand: String,
        arguments: [String],
        host: LoomHostProfile = .current,
        command: String = "loomc",
        preludeFlags: [String] = ["--host-prelude"],
        currentDirectory: URL,
        usageOnBadNewArgs: Bool = false
    ) throws -> CommandOutcome? {
        func require(_ range: ClosedRange<Int>, in parsed: ParsedArguments) throws {
            guard range.contains(parsed.positionals.count) else {
                throw LoomToolError("wrong number of arguments for \(command) \(subcommand). Run \(command) help.")
            }
        }
        switch subcommand {
        case "new":
            let parsed = try parseSubcommand(subcommand, arguments: arguments, allowed: ["--repo"], command: command)
            if usageOnBadNewArgs, !(1...2).contains(parsed.positionals.count) {
                return CommandOutcome(ok: false, message: "Usage: \(command) new <screen|component|plugin> [path] [--json]\n", payload: [:], exitCode: 2, isStderr: true)
            }
            try require(1...2, in: parsed)
            let paths = try LoomScaffold.create(kind: parsed.positionals[0], path: parsed.positionals.dropFirst().first, in: currentDirectory)
            let folder = paths[0].deletingLastPathComponent()
            let shown = folder.standardizedFile.path == currentDirectory.standardizedFile.path ? paths.map(\.lastPathComponent) : paths.map(\.path)
            return CommandOutcome(message: "Created \(shown.joined(separator: ", "))", payload: ["files": paths.map(\.path)])
        case "check":
            let parsed = try parseSubcommand(subcommand, arguments: arguments, allowed: ["--repo", "--profile", "--prelude", "--library", "--trust"], flags: ["--fix", "--dry-run"], command: command)
            try require(0...1, in: parsed)
            let dryRun = parsed.flags.contains("--dry-run")
            guard !dryRun || parsed.flags.contains("--fix") else { throw LoomToolError("--dry-run needs --fix") }
            let env = try resolveEnvironment(parsed, host: host, currentDirectory: currentDirectory)
            let path = try parsed.positionals.first.map { try LoomPortableCheck.resolveScreen($0, root: env.root, currentDirectory: currentDirectory) }
            let report = try LoomPortableCheck.check(path: path, root: env.root, currentDirectory: currentDirectory, profile: env.profile, libraries: env.libraries, trust: env.trust, theme: env.theme, fix: parsed.flags.contains("--fix"), dryRun: dryRun)
            return CommandOutcome(ok: report.ok, message: report.message, payload: report.payload)
        case "contract-test":
            let parsed = try parseSubcommand(subcommand, arguments: arguments, allowed: ["--repo", "--profile", "--contracts", "--prelude", "--reference"], command: command)
            guard parsed.positionals.count <= 1 else { throw LoomToolError("Expected at most one component name") }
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
            let parsed = try parseSubcommand(subcommand, arguments: arguments, allowed: ["--repo", "--profile", "--prelude", "--library", "--trust", "--limit", "--offset"], command: command)
            try require(1...1, in: parsed)
            guard let limit = Int(parsed.values["--limit"] ?? "80") else { throw LoomToolError("--limit takes an integer") }
            guard let offset = Int(parsed.values["--offset"] ?? "0") else { throw LoomToolError("--offset takes an integer") }
            let env = try resolveEnvironment(parsed, host: host, currentDirectory: currentDirectory)
            guard let root = env.root else { throw LoomToolError("A project root is required") }
            let graph = try LoomProjectGraph.graph(parsed.positionals[0], root: root, profile: env.profile, libraries: env.libraries, trust: env.trust, theme: env.theme, limit: limit, offset: offset)
            return CommandOutcome(message: jsonString(graph), payload: graph)
        case "diff":
            let parsed = try parseSubcommand(subcommand, arguments: arguments, allowed: ["--repo", "--points", "--color"], repeatable: [], command: command)
            try require(2...2, in: parsed)
            guard let points = Double(parsed.values["--points"] ?? "0"), points.isFinite, points >= 0 else { throw LoomToolError("--points takes a finite nonnegative number") }
            guard let color = Int(parsed.values["--color"] ?? "0"), color >= 0 else { throw LoomToolError("--color takes a nonnegative integer") }
            let before = resolvePath(parsed.positionals[0], relativeTo: currentDirectory).standardizedFile
            let after = resolvePath(parsed.positionals[1], relativeTo: currentDirectory).standardizedFile
            let changes = try LoomPortableDiff.compare(before: before, after: after, points: points, color: color)
            return CommandOutcome(message: jsonString(changes), payload: ["changes": changes])
        case "find":
            let parsed = try parseSubcommand(subcommand, arguments: arguments, allowed: ["--repo", "--profile"], repeatable: [], command: command)
            let env = try resolveEnvironment(parsed, host: host, currentDirectory: currentDirectory)
            guard !parsed.positionals.isEmpty, let root = env.root else { throw LoomToolError("\(command) find requires visible text and a repository") }
            let strings = env.profile.tooling.stringsPath.map { LoomPortableCheck.loadStrings(root.appendingPathComponent($0)) } ?? [:]
            let matches = try LoomPortableFind.find(parsed.positionals.joined(separator: " "), at: root, strings: strings, hostSources: env.profile.tooling.hostSourceDirectories)
            let lines = matches.map(\.formattedText)
            return CommandOutcome(ok: !matches.isEmpty, message: lines.isEmpty ? "No localization matches" : lines.joined(separator: "\n"), payload: ["matches": matches.map(\.dictionary)])
        case "ast":
            let parsed = try parseSubcommand(subcommand, arguments: arguments, allowed: ["--output", "--repo", "--profile", "--prelude", "--library", "--trust"], command: command)
            try require(2...2, in: parsed)
            let env = try resolveEnvironment(parsed, host: host, currentDirectory: currentDirectory)
            let file = try LoomPortableCheck.resolveScreen(parsed.positionals[0], root: env.root, currentDirectory: currentDirectory)
            let edits = try JSONDecoder().decode([[String: String]].self, from: Data(parsed.positionals[1].utf8))
            let output = parsed.values["--output"].map { resolvePath($0, relativeTo: currentDirectory).standardizedFile }
            let edited = try LoomPortableAST.edit(file: file, edits: edits, output: output, profile: env.profile, libraries: env.libraries, trust: env.trust, theme: env.theme)
            return CommandOutcome(message: edited.diff, payload: ["diff": edited.diff, "source": edited.source])
        case "docs":
            let parsed = try parseSubcommand(subcommand, arguments: arguments, allowed: ["--repo", "--overrides", "--out", "--profile", "--prelude", "--library"], flags: Set(preludeFlags + ["--help"]), command: command)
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
            let parsed = try parseSubcommand(
                subcommand,
                arguments: arguments,
                allowed: ["--repo", "--overrides", "--profile", "--prelude", "--library"],
                command: command
            )
            guard (subcommand == "tools" ? 0...0 : 1...2).contains(parsed.positionals.count) else {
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
