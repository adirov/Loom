import Foundation
import LoomCompiler
import LoomCore
import LoomTools

extension LoomLanguageServer {
    package static func serve(_ arguments: [String], host: LoomHostProfile = .current, command: String = "loomc", currentDirectory: URL = URL(fileURLWithPath: FileManager.default.currentDirectoryPath, isDirectory: true)) -> Int32 {
        do {
            let parsed = try LoomPortableCommandLine.parseSubcommand("lsp", arguments: arguments.filter { $0 != "--stdio" }, allowed: ["--repo", "--profile", "--prelude", "--library", "--trust"], command: command)
            guard parsed.positionals.isEmpty else { throw LoomToolError("wrong number of arguments for \(command) lsp. Run \(command) help.") }
            let env = try LoomPortableCommandLine.resolveEnvironment(parsed, host: host, currentDirectory: currentDirectory)
            LoomHostProfile.current = env.profile
            func path(_ option: String) -> URL? { parsed.values[option].map { URL(fileURLWithPath: $0, relativeTo: currentDirectory).standardizedFileURL } }
            let server = LoomLanguageServer(profile: env.profile, libraries: env.libraries, trust: env.trust, root: env.root, preludeFile: path("--prelude") ?? path("--profile").flatMap(preludeFile))
            return server.run(input: .standardInput, output: .standardOutput)
        } catch {
            FileHandle.standardError.write(Data("\(error)\n".utf8))
            return 2
        }
    }

    private static func preludeFile(in profile: URL) -> URL? {
        guard let data = try? Data(contentsOf: profile.appendingPathComponent(LoomHostProfileFile.fileName)), let file = try? JSONDecoder().decode(LoomHostProfileFile.self, from: data) else { return nil }
        return try? file.prelude.map { try LoomHostProfileFile.resolve($0, in: profile) }
    }
}
