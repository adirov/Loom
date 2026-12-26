import Foundation
import LoomCompiler
import LoomCore
import LoomUI
import LoomFuzz
import LoomLanguageServer
import LoomTools

public struct LoomCommandLine {
    public struct Host {
        public var profile: LoomHostProfile
        public var command: String
        public var overridesFolderName: String
        public var stringsPath: String?
        public var preludeFlags: [String]

        public init(profile: LoomHostProfile = .current, command: String = "loomc", overridesFolderName: String = "Loom Screens", stringsPath: String? = nil, preludeFlags: [String] = ["--host-prelude"]) {
            self.profile = profile
            self.command = command
            self.overridesFolderName = overridesFolderName
            self.stringsPath = stringsPath
            self.preludeFlags = preludeFlags
        }
    }

    let args: [String]
    var host: Host

    public static func main(_ arguments: [String] = CommandLine.arguments, host: Host = Host()) -> Never {
        var command = LoomCommandLine(args: arguments, host: host)
        command.run()
    }

    private func repositoryRoot() -> URL? {
        if let r = LoomPortableCommandLine.option("--repo", in: args) { return URL(fileURLWithPath: r) }
        return host.profile.tooling.repositoryRoot(from: URL(fileURLWithPath: FileManager.default.currentDirectoryPath), levels: 8)
    }

    private func makeHost() -> LoomDirectoryHost {
        let root = repositoryRoot()
        lazy var bundledScreens = root.map { LoomPortableCheck.repositoryScreens(root: $0) } ?? [:]
        let overrides = LoomPortableCommandLine.option("--overrides", in: args).map { URL(fileURLWithPath: $0) } ?? FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent(host.overridesFolderName)
        let out = LoomPortableCommandLine.option("--out", in: args).map { URL(fileURLWithPath: $0) } ?? FileManager.default.temporaryDirectory.appendingPathComponent("loom-renders")
        let themeDir = LoomDirectoryHost.themeDirectory(overrides: overrides, root: root, tooling: host.profile.tooling)
        let exported = themeDir.map { LoomTheme.importThemes(from: $0) } ?? []
        var themes: [(name: String, theme: LoomTheme)] = exported.isEmpty ? [("Light", .light), ("Dark", .dark)] : exported
        if let bytes = host.profile.iconTable, let icons = try? LoomIconSet(bytes: Array(bytes)) {
            for index in themes.indices { themes[index].theme.icons = icons }
        }
        let stringsPath = host.stringsPath
        let strings = root.flatMap { root in stringsPath.map { LoomPortableCheck.loadStrings(root.appendingPathComponent($0)) } } ?? [:]
        let first = themes[0].theme
        var context = LoomUIContext(theme: first, localize: { strings[$0] ?? $0 })
        context.libraries = host.profile.libraries()
        let directoryHost = LoomDirectoryHost(
            bundled: { bundledScreens },
            overrides: overrides,
            renderDirectory: out,
            prelude: host.profile.prelude,
            vocabulary: LoomDirectoryHost.vocabulary(first, themeDirectory: themeDir),
            context: { context },
            themes: { themes },
            strings: { strings }
        )
        directoryHost.onDemo = { source, title, id in
            LoomEditorWindow.runApplication {
                directoryHost.onDemo = nil
                directoryHost.demo(source: source, title: title, id: id)
            }
        }
        return directoryHost
    }

    private mutating func applyProfileOptions() {
        do {
            host.profile = try LoomPortableCommandLine.applyProfileOptions(args: args, base: host.profile, preludeFlags: host.preludeFlags).profile
            LoomHostProfile.current = host.profile
        } catch {
            FileHandle.standardError.write(Data("\(error)\n".utf8))
            exit(1)
        }
    }

    private mutating func run() -> Never {
        LoomHostProfile.current = host.profile
        LoomCompilation.useInProcessCompiler()
        if args.count > 1, args[1] == "lsp" { exit(LoomLanguageServer.serve(Array(args.dropFirst(2)), host: host.profile, command: host.command)) }
        let docsWords = LoomPortableCommandLine.docsWords(in: args)
        let developerCLI = ProcessInfo.processInfo.environment["LOOM_DEVELOPER_CLI"] == "1"
        let developerCommand = args.count > 1 && LoomDeveloperCommand.commands.contains(args[1]) &&
            (args[1] != "docs" || args.contains("--json") || docsWords.first == "cli")
        if developerCLI || developerCommand {
            let result = LoomDeveloperCommand(program: developerCLI ? "loom" : host.command).run(Array(args.dropFirst()))
            LoomPortableCommandLine.exitWith(LoomPortableCommandLine.format(result, wantsJSON: args.contains("--json")))
        }

        if let code = LoomFuzzCommand.run(args, repositoryRoot: repositoryRoot(), corpusDirectory: host.profile.tooling.fuzzCorpusDirectory, screens: LoomPortableCheck.repositoryScreens) { exit(code) }

        switch args.dropFirst().first {
        case "docs":
            applyProfileOptions()
            let directoryHost = makeHost()
            let topic = docsWords.isEmpty ? nil : docsWords.joined(separator: " ")
            LoomPortableCommandLine.exitWith(LoomPortableCommandLine.lookupDocs(
                topic: topic,
                profile: host.profile,
                repositoryRoot: repositoryRoot(),
                components: directoryHost.components(),
                vocabulary: directoryHost.vocabulary,
                libraries: directoryHost.libraries
            ))
        case "tools":
            print(LoomAgentTools.schemas)
            exit(0)
        case "tool" where args.count >= 3:
            let json = args.count > 3 && !args[3].hasPrefix("--") ? args[3] : "{}"
            let output = LoomAgentTools(host: makeHost()).callJSON(args[2], json)
            print(output)
            exit(output.contains("\"ok\" : true") ? 0 : 1)
        default:
            LoomPortableCommandLine.exitWith(LoomPortableCommandLine.run(args, host: host.profile, command: host.command, preludeFlags: host.preludeFlags))
        }
    }
}
