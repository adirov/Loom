import CLoomBridge
import Foundation
import LoomBridge
import LoomCore

struct CompilerReply: Decodable {
    struct Reference: Decodable { let key: String, line: Int }
    let strings: [Reference]?, imports: [String]?
    let blocks: [FixtureBlock]?, fixtureError: String?
    let exports: [ModuleExport]?
    let lexFailure: Diagnostic?, spanning: [[Int]]?, tokens: [EditorToken]?, comments: [[Int]]?, points: [[Int]]?, end: Int?, timer: Bool?
    struct Diagnostic: Decodable {
        struct Edit: Decodable { let offset: Int, old: String, new: String }
        let message: String, line: Int, column: Int, file: String?, strict: Bool, module: Bool
        let edits: [Edit]?, fields: [[String]]?, isEnum: Bool?

        var error: CompileError {
            let fix = edits.map { LoomSourceFix($0.map { .init(offset: $0.offset, old: $0.old, new: $0.new) }) }
            return CompileError(message: message, line: line, column: column, file: file, strict: strict, fix: fix, isViewlessModule: module)
        }
    }

    struct Symbols: Decodable {
        let calls: [LoomSymbol], exprs: [Int32: LoomSymbol], nodeSites: [Int32: LoomSourceSite], nodeCalls: [Int32: Int32]
        let functions: [String: [Int]]
        func decoded() throws -> LoomDebugSymbols {
            let result = LoomDebugSymbols()
            (result.calls, result.exprs, result.nodeSites, result.nodeCalls) = (calls, exprs, nodeSites, nodeCalls)
            result.documentFunctions = try functions.mapValues { pair in
                guard pair.count == 2, let index = Int32(exactly: pair[0]) else { throw LoomBridgeError.failed }
                return index == -2 ? .higherOrder : index == -1 ? .action(async: pair[1] != 0) : .pure(index: index, arity: pair[1])
            }
            return result
        }
    }

    let failure: Diagnostic?, warnings: [Diagnostic]?, families: [String]?, sections: [[String]]?, result: Bool?, spent: Int
    let symbols: Symbols?, map: [Int32: Range<Int>]?
    let text: String?, bindings: [String]?
    var document: Data?

    static func text(_ input: [String: Any]) throws -> String {
        guard let value = try request(input).text else { throw LoomBridgeError.failed }
        return value
    }

    static func request(_ input: [String: Any], fixture: (([UInt8]) -> [UInt8]?)? = nil, modules: LoomModuleResolver? = nil, resources: ((String) -> String?)? = nil, warnings: ((CompileError) -> Void)? = nil, usedFamilies: ([String]) -> Void = { _ in }, spent: (Int) -> Void = { _ in }) throws -> Self {
        let request = try JSONSerialization.data(withJSONObject: input)
        let resolve: (UInt32, [UInt8]) -> [UInt8]? = { kind, bytes in
            if kind == 0 { return Array(request) }
            if kind == 3 { return fixture?(bytes) }
            if kind == 2 { return resources?(String(decoding: bytes, as: UTF8.self)).map { Array($0.utf8) } }
            guard kind == 1, let query = try? JSONSerialization.jsonObject(with: Data(bytes)) as? [String: Any], let path = query["path"] as? String else { return nil }
            let reply: [String: String]
            do {
                let module = try LoomBuiltinModules.source(path) ?? (modules ?? LoomBuiltinModules.noFiles)(path, query["importer"] as? String)
                reply = ["id": module.id, "text": module.text]
            } catch { reply = ["error": String(describing: error)] }
            return (try? JSONEncoder().encode(reply)).map(Array.init)
        }
        let thread = Thread.current.threadDictionary, key = "LoomCompiler.resolve", previous = thread[key]
        thread[key] = resolve
        defer { thread[key] = previous }
        let packet = try loom_compiler_run { _, kind, request, length in
            var question = [UInt8](repeating: 0, count: length)
            guard let resolve = Thread.current.threadDictionary["LoomCompiler.resolve"] as? (UInt32, [UInt8]) -> [UInt8]?,
                  loom_bridge_read(request, &question, length), let bytes = resolve(kind, question) else { return }
            _ = loom_page_answer(request, bytes, bytes.count)
        }.bytes()
        guard let split = packet.firstIndex(of: 10) else { throw LoomBridgeError.failed }
        var reply = try JSONDecoder().decode(Self.self, from: Data(packet[..<split]))
        spent(reply.spent)
        usedFamilies(reply.families ?? [])
        if let warnings { reply.warnings?.forEach { warnings($0.error) } }
        if let failure = reply.failure {
            if let fields = failure.fields, let isEnum = failure.isEnum {
                throw TypeCompletion(fields: fields.compactMap { $0.count == 2 ? ($0[0], $0[1]) : nil }, isEnum: isEnum)
            }
            throw failure.error
        }
        reply.document = Data(packet[(split + 1)...])
        return reply
    }
}

extension LoomCompiler {
    public static func isModuleSource(_ source: String) -> Bool {
        (try? CompilerReply.request(["operation": "isModule", "source": source]).result) == true
    }

    public static func loadsOnlyModules(_ source: String, sourceID: String?, resolver: @escaping LoomModuleResolver) throws -> Bool {
        try CompilerReply.request(["operation": "loadsOnlyModules", "source": source, "id": sourceID as Any], modules: resolver).result == true
    }

    private static func declarations(_ libraries: LoomLibraries) -> [[String: Any]] {
        libraries.libraries.values.map { library in
            let functions: [[String: Any]] = library.functions.map { f in
                ["name": f.name, "kind": f.kind.name, "parameters": f.parameters, "optional": f.optional,
                 "access": f.access.name, "returnType": f.returnType as Any, "refusal": libraries.refusal(f.name, f) as Any]
            }
            return ["name": library.name, "binding": library.binding as Any, "functions": functions]
        }
    }

    static func compileDocument(_ source: String, preparePrelude: () throws -> PreparedPrelude?, libraries: LoomLibraries?, trust: LoomTrust, resources: ((String) -> String?)?, modules: LoomModuleResolver? = nil, sourceID: String? = nil, theme: LoomThemeVocabulary? = nil, performanceChecks: Bool = false, warnings: ((CompileError) -> Void)?, includesSourceMap: Bool, moduleParseCache: ModuleParseCache? = nil, localizationReferences: (([(key: String, line: Int)]) -> Void)? = nil, usedFamilies: ([String]) -> Void = { _ in }, spent: (Int) -> Void = { _ in }, prune: Bool = false) throws -> (document: Document, sourceMap: [Int32: Range<Int>]) {
        guard trust == .app || source.utf8.count <= LoomRuntimeLimits.sourceBytes else { throw CompileError(message: "source is larger than 1 MiB", line: 1, column: 1) }
        let prelude = try preparePrelude() ?? moduleParseCache?.emptyPrelude.get()
        let registry = libraries ?? LoomLibraries.standard
        var input: [String: Any] = ["operation": "compile", "prune": prune, "source": source, "id": sourceID as Any, "prelude": prelude?.text as Any,
                                    "trust": trust.name, "lints": warnings != nil, "checks": performanceChecks, "resources": resources != nil,
                                    "modules": modules != nil || !LoomBuiltinModules.hostNames.isEmpty, "libraries": declarations(registry)]
        if let theme { input["colors"] = Array(theme.colors); input["fonts"] = Array(theme.fonts) }
        let result = try CompilerReply.request(input, modules: modules, resources: resources, warnings: warnings, usedFamilies: usedFamilies, spent: spent)
        guard let data = result.document else { throw LoomBridgeError.failed }
        var document = try Document(data: data, limits: trust == .app ? .bundled : DecodeLimits())
        if let problem = registry.violation(document, trust: trust) { throw CompileError(message: problem, line: 1, column: 1) }
        if trust < .app, document.sources.count > LoomRuntimeLimits.sourceSubscriptions { throw CompileError(message: "too many source subscriptions", line: 1, column: 1) }
        document.symbols = try result.symbols?.decoded()
        if let localizationReferences { localizationReferences(try LoomSourceIndex.scan(source).strings) }
        return (document, includesSourceMap ? result.map ?? [:] : [:])
    }
}


package final class ModuleParseCache {
    let emptyPrelude = Result { try LoomCompiler.PreparedPrelude("") }
    package init() {}
}

extension LoomCompiler.PreparedPrelude {
    public init(_ source: String) throws {
        text = source
        familyNames = try CompilerReply.request(["operation": "prepare", "source": source]).families ?? []
    }

    init(_ bundle: LoomPreludeBundle) throws { try self.init(bundle.text) }

    public func appending(_ source: String) throws -> Self {
        if var bundle = LoomPreludeBundle(text) {
            let owners = bundle.owners()
            let names = LoomPreludeNames.declared(in: source)
            bundle.append(source, toFamily: names.first.flatMap { owners[$0] })
            return try Self(bundle)
        }
        return try Self(text + "\n" + source)
    }

    public func families(referencing texts: [String]) -> [(name: String, text: String)] {
        let reply = try? CompilerReply.request(["operation": "families", "source": text, "texts": texts])
        return reply?.sections?.compactMap { $0.count == 2 ? ($0[0], $0[1]) : nil } ?? []
    }
}

public enum LoomSourceIndex {
    public static func scan(_ source: String) throws -> (strings: [(key: String, line: Int)], imports: [String]) {
        let reply = try CompilerReply.request(["operation": "index", "source": source])
        return (reply.strings?.map { ($0.key, $0.line) } ?? [], reply.imports ?? [])
    }
}

public struct LoomElementSource {
    private let source: String

    public init(_ source: String) throws {
        _ = try CompilerReply.request(["operation": "parse", "source": source])
        self.source = source
    }

    public func restoring(_ id: String, property: String?, from prior: String) throws -> String {
        try CompilerReply.text(["operation": "restore", "source": source, "element": id, "property": property as Any, "prior": prior])
    }

    public static func edit(_ source: String, _ operation: [String: String]) throws -> String {
        try CompilerReply.text(["operation": "edit", "source": source, "edit": operation])
    }
}

public enum LoomComponentLayout {
    public static func replacement(_ source: String, for definition: String) throws -> String {
        try CompilerReply.text(["operation": "layout", "source": source, "definition": definition])
    }
}

public enum LoomShaderLanguage {
    public static func compile(_ source: String, name: String) throws -> LoomShaderProgram {
        do {
            let reply = try CompilerReply.request(["operation": "shader", "name": name, "source": source])
            guard let data = reply.document, let value = LoomJSON.decodeUTF8(data, maxBytes: 1 << 24, maxNodes: 1 << 20, maxDepth: 48) else { throw LoomBridgeError.failed }
            return try LoomShaderProgram(value: value)
        } catch let e as CompileError {
            throw ShaderLanguageError(message: e.message, line: e.line, column: e.column)
        }
    }
}
