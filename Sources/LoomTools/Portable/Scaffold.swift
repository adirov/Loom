import CLoomBridge
import Foundation
import LoomBridge
import LoomCore

enum LoomToolRequest {
    static func run(_ operation: String, _ fields: [String: Any]) throws -> Data {
        var request = fields
        request["operation"] = operation
        let input = try [UInt8](JSONSerialization.data(withJSONObject: request))
        let result = try loom_cli_request(["step", "contracts", "profile", "live", "mockup", "toolSpecs"].contains(operation) ? 1 : 0, input, input.count).bytes()
        guard let status = result.first else { throw LoomBridgeError.failed }
        guard status == 0 else { throw LoomToolError(String(decoding: result.dropFirst(), as: UTF8.self)) }
        return Data(result.dropFirst())
    }

    static func environment(_ registry: LoomLibraries, prelude: String?) throws -> [String: Any] {
        var request: [String: Any] = [:]
        request["prelude"] = prelude
        request["modules"] = Dictionary(uniqueKeysWithValues: LoomHostModules.names.map { ($0, LoomHostModules.text($0) ?? "") })
        if registry.libraries != LoomLibraries.standard.libraries {
            request["libraries"] = try registry.libraries.values.map { try JSONSerialization.jsonObject(with: LoomLibraryManifest.data($0)) }
        }
        return request
    }

    static func usage(_ command: String, _ flags: [String], developer: Bool) -> String {
        do {
            return String(decoding: try run("usage", ["command": command, "flags": flags, "developer": developer]), as: UTF8.self)
        } catch {
            return String(describing: error)
        }
    }
}

package enum LoomScaffold {
    package static func create(kind: String, path: String?, in directory: URL) throws -> [URL] {
        var fields = ["kind": kind, "directory": directory.path]
        fields["path"] = path
        let data = try LoomToolRequest.run("scaffold", fields)
        return try JSONDecoder().decode([String].self, from: data).map { URL(fileURLWithPath: $0) }
    }

    static func files(kind: String, name: String) throws -> [(String, String)] {
        struct File: Decodable { let name, text: String }
        let data = try LoomToolRequest.run("templates", ["kind": kind, "name": name])
        return try JSONDecoder().decode([File].self, from: data).map { ($0.name, $0.text) }
    }
}
