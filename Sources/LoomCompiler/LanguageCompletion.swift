import CLoomBridge
import LoomBridge
import Foundation
import LoomCore

struct CompletionTokenSnapshot {
    let document: LoomBridgeObject?

    static func scan(_ source: String, previousSource: String? = nil, previous: Self? = nil) -> Self {
        let id = previousSource == nil ? 0 : previous?.document?.id ?? 0
        return withExtendedLifetime(previous) {
            Self(document: try? LoomBridgeObject(loom_compiler_symbols(id, source, source.utf8.count)))
        }
    }

    var tokens: [Token] {
        var reply = symbolQuery("tokens", [.int(0)], in: document)
        guard let text = reply.text(), let tokens = try? JSONDecoder().decode([EditorToken].self, from: Data(text.utf8)) else { return [] }
        return (try? tokens.map { try $0.token(0, 1) }) ?? []
    }
}

extension LoomRustReader {
    mutating func optionalText() -> String? { byte() == 1 ? text() : nil }

    mutating func symbolRange() -> NSRange? {
        guard let location = count(), let length = count() else { return nil }
        return NSRange(location: location, length: length)
    }

    mutating func parameterDocs() -> [LoomParameterDoc]? {
        items(minimum: 8) { input -> LoomParameterDoc? in
            guard let name = input.text() else { return nil }
            let type = input.optionalText(), fallback = input.optionalText()
            guard let optional = input.byte() else { return nil }
            return LoomParameterDoc(name: name, type: type, defaultValue: fallback, optional: optional != 0, summary: input.optionalText())
        }
    }

    mutating func pairs() -> [(String, String)]? {
        items(minimum: 8) { input -> (String, String)? in
            guard let name = input.text(), let value = input.text() else { return nil }
            return (name, value)
        }
    }
}

func symbolQuery(_ command: String, _ values: [Value], in document: LoomBridgeObject? = nil) -> LoomRustReader {
    let bytes = LoomRustPacket(.list([.string(command)] + values)).bytes
    let output = try? withExtendedLifetime(document) { try loom_symbol_query(document?.id ?? 0, bytes, bytes.count).bytes() }
    return LoomRustReader(output ?? [])
}

struct DocumentSymbols {
    enum CursorScope: UInt8, Equatable {
        case topLevel
        case view
        case action
        case scene3D
        case textSpans
        case source
        case typeAnnotation
        case typeBody
    }

    struct StateInfo {
        let name: String, typeName: String?, sourceCall: String?
        let range: NSRange
    }

    struct FunctionInfo {
        let name: String, params: [LoomParameterDoc], returnType: String?
        let isAsync: Bool, range: NSRange
    }

    struct ComponentInfo {
        let name: String, params: [LoomParameterDoc], range: NSRange
    }

    struct HandlerInfo {
        let name: String, params: [String], range: NSRange
    }

    struct LocalInfo {
        let name: String, typeName: String?, range: NSRange
        let scopeEnd: Int

        static func read(_ input: inout LoomRustReader) -> Self? {
            guard let name = input.text() else { return nil }
            let typeName = input.optionalText()
            guard let range = input.symbolRange(), let scope = input.symbolRange() else { return nil }
            return Self(name: name, typeName: typeName, range: range, scopeEnd: NSMaxRange(scope))
        }
    }

    let document: LoomBridgeObject?
    let source: String, importedLibraries: Set<String>
    let moduleAliases: [String: String], states: [StateInfo]
    let functions: [FunctionInfo], components: [ComponentInfo], handlers: [HandlerInfo]
    let types: [String: (fields: [(String, String)], range: NSRange)]
    let enums: [String: (cases: [String], range: NSRange)], locals: [LocalInfo]

    static func scan(_ source: String, snapshot: CompletionTokenSnapshot? = nil) -> DocumentSymbols {
        DocumentSymbols(source: source, snapshot: snapshot ?? CompletionTokenSnapshot.scan(source))
    }

    private init(source: String, snapshot: CompletionTokenSnapshot) {
        self.source = source
        document = snapshot.document
        var data = symbolQuery("declarations", [.int(0)], in: document)
        importedLibraries = Set(data.items { $0.text() } ?? [])
        moduleAliases = Dictionary(data.pairs() ?? [], uniquingKeysWith: { _, next in next })
        states = data.items { input -> StateInfo? in
            guard let name = input.text() else { return nil }
            let type = input.optionalText(), call = input.optionalText()
            guard let range = input.symbolRange() else { return nil }
            return StateInfo(name: name, typeName: type, sourceCall: call, range: range)
        } ?? []
        functions = data.items { input -> FunctionInfo? in
            guard let name = input.text(), let params = input.parameterDocs() else { return nil }
            let result = input.optionalText()
            guard let flag = input.byte(), let range = input.symbolRange() else { return nil }
            return FunctionInfo(name: name, params: params, returnType: result, isAsync: flag != 0, range: range)
        } ?? []
        components = data.items { input -> ComponentInfo? in
            guard let name = input.text(), let params = input.parameterDocs(), let range = input.symbolRange() else { return nil }
            return ComponentInfo(name: name, params: params, range: range)
        } ?? []
        handlers = data.items { input -> HandlerInfo? in
            guard let name = input.text(), let params = input.items({ $0.text() }), let range = input.symbolRange() else { return nil }
            return HandlerInfo(name: name, params: params, range: range)
        } ?? []
        let records = data.items { input -> (String, ([(String, String)], NSRange))? in
            guard let name = input.text(), let fields = input.pairs(), let range = input.symbolRange() else { return nil }
            return (name, (fields, range))
        } ?? []
        types = Dictionary(records, uniquingKeysWith: { _, next in next })
        let cases = data.items { input -> (String, ([String], NSRange))? in
            guard let name = input.text(), let names = input.items({ $0.text() }), let range = input.symbolRange() else { return nil }
            return (name, (names, range))
        } ?? []
        enums = Dictionary(cases, uniquingKeysWith: { _, next in next })
        locals = data.items(LocalInfo.read) ?? []
    }

    private func query(_ command: String, _ offset: Int, _ arguments: Value...) -> LoomRustReader {
        symbolQuery(command, [.int(offset)] + arguments, in: document)
    }

    func scope(at offset: Int) -> CursorScope {
        var input = query("scope", offset)
        return input.byte().flatMap(CursorScope.init(rawValue:)) ?? .topLevel
    }

    func localsInScope(at offset: Int) -> [LoomDocEntry] {
        var input = query("locals", offset)
        return input.items(minimum: 32) { $0.completionEntry() } ?? []
    }

    func allDocEntries() -> [LoomDocEntry] {
        var input = query("entries", 0)
        return input.items(minimum: 32) { $0.completionEntry() } ?? []
    }
}

extension LoomCompletion {
    static func typedMembers(_ source: String, replacing range: NSRange, data: LoomCompletionData, tokens: [Token] = []) -> [LoomCompletionItem]? {
        EditorRequest("members", source, NSMaxRange(range), data)?.completion()?.1
    }

    static func browserModuleEntries(_ source: String, data: LoomCompletionData) -> [LoomDocEntry] {
        guard let request = EditorRequest("modules", source, 0, data) else { return [] }
        var input = request.reader
        return input.items { request.entry(&$0) } ?? []
    }
}
