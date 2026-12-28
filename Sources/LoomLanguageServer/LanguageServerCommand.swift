import CLoomBridge
import Foundation
import LoomCore
import LoomTools

package enum LoomLanguageServer {
    package static func run(_ arguments: [String], host: LoomHostProfile = .current, command: String = "loomc", currentDirectory: URL = URL(fileURLWithPath: FileManager.default.currentDirectoryPath, isDirectory: true)) -> Int32 {
        let tooling = host.tooling, libraries = host.libraries().libraries
        let choices = tooling.completion.stringChoices.mapValues { ["values": $0.values, "detail": $0.detail] as [String: Any] }
        var described: [String: Any] = ["name": host.name, "corpus": tooling.fuzzCorpusDirectory as Any, "completion": ["libraryOrder": tooling.completion.libraryOrder, "stringChoices": choices] as [String: Any]]
        described["prelude"] = host.prelude
        described["preludeDocs"] = host.preludeDocs
        described["strings"] = tooling.stringsPath
        described["root"] = tooling.repositoryRoot(from: currentDirectory)?.path
        described["modules"] = Dictionary(uniqueKeysWithValues: LoomHostModules.names.map { ($0, LoomHostModules.text($0) ?? "") })
        if libraries != LoomLibraries.standard.libraries {
            described["libraries"] = libraries.values.sorted { $0.name < $1.name }.compactMap { try? JSONSerialization.jsonObject(with: LoomLibraryManifest.data($0)) }
        }
        guard let launch = try? [UInt8](JSONSerialization.data(withJSONObject: ["arguments": arguments, "command": command, "host": described] as [String: Any])) else { return 1 }
        var code: UInt8 = 1
        return loom_cli_run(0, launch, launch.count, &code, 1) == LOOM_BRIDGE_DONE ? Int32(code) : 1
    }
}
