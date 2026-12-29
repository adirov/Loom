import CLoomBridge
import LoomBridge
import Foundation
import LoomCore

public struct LoomLibraryManifest: Codable {
    struct Function: Codable {
        struct Parameter: Codable {
            let name: String
            let type: String
            let nullable: Bool
        }

        let name: String
        let parameters: [String]
        let parameterDetails: [Parameter]?
        let optional: Int
        let kind: String
        let access: String
        let summary: String
        let permission: String?
        let returnType: String?
        let examples: [String]?
        let sensitive: String?
    }

    let name: String
    let summary: String
    let binding: String?
    let functions: [Function]

    private static let kinds = Dictionary(uniqueKeysWithValues: LoomFunction.Kind.allCases.map { ($0.name, $0) })
    private static let sensitivities = Dictionary(uniqueKeysWithValues: LoomSensitivity.allCases.map { (String(describing: $0), $0) })

    public static func load(_ file: URL) throws -> LoomLibrary {
        let manifest = try LoomPortableJSON.decode(Self.self, file: file, Self.init)
        let functions = try manifest.functions.map { function -> LoomFunction in
            let sensitive = function.sensitive.flatMap { sensitivities[$0] }
            guard function.sensitive == nil || sensitive != nil, let kind = kinds[function.kind],
                  let access = LoomAccess(named: function.access) else { throw LoomBridgeError.failed }
            let types: [String]
            if let details = function.parameterDetails, details.map(\.name) == function.parameters {
                types = details.map { $0.type + ($0.nullable ? "?" : "") }
            } else {
                types = []
            }
            return LoomFunction(function.name, function.parameters, parameterTypes: types, optional: function.optional,
                                kind: kind, access: access, returnType: function.returnType, permission: function.permission,
                                example: function.examples?.first, sensitive: sensitive, summary: function.summary)
        }
        return LoomLibrary(name: manifest.name, summary: manifest.summary, binding: manifest.binding, functions: functions)
    }

    public static func data(_ library: LoomLibrary) throws -> Data {
        let functions = library.functions.map { function -> Function in
            let details = function.parameterTypes.count == function.parameters.count && !function.parameters.isEmpty
                ? zip(function.parameters, function.parameterTypes).map { name, type in
                    Function.Parameter(name: name, type: type.hasSuffix("?") ? String(type.dropLast()) : type, nullable: type.hasSuffix("?"))
                }
                : nil
            return Function(name: function.name, parameters: function.parameters, parameterDetails: details, optional: function.optional,
                            kind: function.kind.name, access: function.access.name, summary: function.summary, permission: function.permission,
                            returnType: function.returnType, examples: function.example.map { [$0] }, sensitive: function.sensitive.map { String(describing: $0) })
        }
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        return try encoder.encode(LoomLibraryManifest(name: library.name, summary: library.summary, binding: library.binding, functions: functions))
    }
}

extension LoomLibraryManifest {
    init(_ data: Data) throws {
        let bytes = try loom_cli_request(2, Array(data), data.count).bytes()
        guard bytes.first == 0 else { throw LoomToolError(String(decoding: bytes.dropFirst(), as: UTF8.self)) }
        var input = LoomRustReader(bytes, start: 1)
        guard let name = input.text(), let summary = input.text() else { throw LoomBridgeError.failed }
        let binding = input.text()
        guard let functions = input.items(Function.read), input.isAtEnd else { throw LoomBridgeError.failed }
        self.init(name: name, summary: summary, binding: binding, functions: functions)
    }
}

extension LoomLibraryManifest.Function {
    static func read(_ input: inout LoomRustReader) -> Self? {
        guard let name = input.text(), let kind = input.text(), let access = input.text(), let summary = input.text(),
              let optional = input.count(), let parameters = input.items({ $0.text() }) else { return nil }
        let details = input.items { item -> Parameter? in
            guard let name = item.text(), let type = item.text(), let flag = item.byte() else { return nil }
            return Parameter(name: name, type: type, nullable: flag != 0)
        }
        return Self(name: name, parameters: parameters, parameterDetails: details, optional: optional, kind: kind, access: access,
                    summary: summary, permission: input.text(), returnType: input.text(), examples: input.items { $0.text() }, sensitive: input.text())
    }
}
