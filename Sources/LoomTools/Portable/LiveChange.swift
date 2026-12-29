import Foundation

struct LoomLiveRules {
    let themePath: String?
    let preludePath: String?
    let librariesPath: String?
    let preludeFamiliesDirectory: String?

    func read<T: Decodable>(_ type: T.Type, _ action: String, _ fields: [String: Any]) throws -> T {
        var request = fields
        request["action"] = action
        request["theme"] = themePath
        request["prelude"] = preludePath
        request["libraries"] = librariesPath
        request["families"] = preludeFamiliesDirectory
        return try JSONDecoder().decode(type, from: LoomToolRequest.run("live", request))
    }

    struct Effects: Decodable {
        let reloadsPrelude: Bool
        let reloadsLibraries: Bool
        let reloadsAppearance: Bool
        let reloadsMocks: Bool
    }

    struct Plan: Decodable {
        let index: [String: String]?
        let sources: Set<String>
        let compile: Set<String>
        let retry: Set<String>
    }
}
