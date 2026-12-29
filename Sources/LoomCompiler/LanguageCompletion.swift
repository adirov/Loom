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

    func isAfterAwait(at location: Int, dotted: Bool) -> Bool { query("await", location, .bool(dotted)).firstFlag }

    func localsInScope(at offset: Int) -> [LocalInfo] {
        var input = query("locals", offset)
        return input.items(LocalInfo.read) ?? []
    }

    func localForDocumentation(named name: String, at offset: Int) -> LocalInfo? {
        var input = query("documented", offset, .string(name))
        return LocalInfo.read(&input)
    }

    func hasLocalOrState(named name: String, at offset: Int) -> Bool { query("value", offset, .string(name)).firstFlag }

    func variableType(named name: String, at offset: Int) -> String? {
        var input = query("type", offset, .string(name))
        return input.text()
    }

    func recordFields(forType raw: String) -> [(String, String)]? {
        var input = query("fields", 0, .string(raw))
        return input.pairs()
    }

    func expectedEnumName(beforeDotAt dotPos: Int) -> String? {
        var input = query("enum", dotPos)
        return input.text()
    }

    func isComparison(beforeDotAt dotPos: Int) -> Bool { query("comparison", dotPos).firstFlag }

    func stateDoc(_ s: StateInfo) -> LoomDocEntry {
        var sig = "state \(s.name)"
        if let t = s.typeName { sig += ": \(t)" }
        if let src = s.sourceCall { sig += " from \(src)(...)" }
        let summary = s.sourceCall.map { "State slot fed by \($0)." } ?? (s.typeName.map { "State slot of type \($0)." } ?? "Document state slot.")
        return LoomDocEntry(name: s.name, qualifiedName: s.name, category: "This Document", kind: .state, signature: sig, returnType: s.typeName, summary: summary, insertTemplate: s.name, sourceLocation: .document(s.range))
    }

    func localDoc(_ l: LocalInfo) -> LoomDocEntry {
        let sig = l.typeName.map { "let \(l.name): \($0)" } ?? "let \(l.name)"
        let summary = l.typeName.map { "Local value of type \($0)." } ?? "Local variable or parameter in scope."
        return LoomDocEntry(name: l.name, qualifiedName: l.name, category: "This Document", kind: .state, signature: sig, returnType: l.typeName, summary: summary, insertTemplate: l.name, sourceLocation: .document(l.range))
    }

    func functionDoc(_ f: FunctionInfo) -> LoomDocEntry {
        let pSig = f.params.map(\.displayLabel).joined(separator: ", ")
        var sig = "\(f.isAsync ? "async " : "")func \(f.name)(\(pSig))"
        if let r = f.returnType { sig += " -> \(r)" }
        let insert = "\(f.name)(\(f.params.map { "\($0.name): " }.joined(separator: ", ")))"
        return LoomDocEntry(name: f.name, qualifiedName: f.name, category: "This Document", kind: f.isAsync ? .async : .pure, signature: sig, parameters: f.params, returnType: f.returnType, summary: "Document helper function.", insertTemplate: insert, sourceLocation: .document(f.range))
    }

    func componentDoc(_ c: ComponentInfo) -> LoomDocEntry {
        let pSig = c.params.map(\.displayLabel).joined(separator: ", ")
        let sig = "\(c.name)(\(pSig))"
        let insertArgs = c.params.map { "\($0.name): " }.joined(separator: ", ")
        let insert = c.params.isEmpty ? "\(c.name)()" : "\(c.name)(\(insertArgs))"
        return LoomDocEntry(name: c.name, qualifiedName: c.name, category: "This Document", kind: .component, signature: sig, parameters: c.params, summary: "Document component.", insertTemplate: insert, sourceLocation: .document(c.range))
    }

    func handlerDoc(_ h: HandlerInfo) -> LoomDocEntry {
        let sig = "on \(h.name)(\(h.params.joined(separator: ", ")))"
        return LoomDocEntry(name: h.name, qualifiedName: h.name, category: "This Document", kind: .action, signature: sig, parameters: h.params.map { LoomParameterDoc(name: $0) }, summary: "Document event handler.", sourceLocation: .document(h.range))
    }

    func typeDoc(_ name: String) -> LoomDocEntry? {
        guard let info = types[name] else { return nil }
        let fieldsStr = info.fields.map { "\($0.0): \($0.1)" }.joined(separator: ", ")
        let sig = "type \(name) { \(fieldsStr) }"
        return LoomDocEntry(name: name, qualifiedName: name, category: "This Document", kind: .type, signature: sig, returnShape: "{ \(fieldsStr) }", summary: "Document record type with \(info.fields.count) field\(info.fields.count == 1 ? "" : "s").", insertTemplate: name, sourceLocation: .document(info.range))
    }

    func enumDoc(_ name: String) -> LoomDocEntry? {
        guard let info = enums[name] else { return nil }
        let casesStr = info.cases.joined(separator: ", ")
        let sig = "enum \(name) { \(casesStr) }"
        return LoomDocEntry(name: name, qualifiedName: name, category: "This Document", kind: .type, signature: sig, returnShape: casesStr, summary: "Document enum with cases: \(casesStr).", insertTemplate: name, sourceLocation: .document(info.range))
    }

    func allDocEntries() -> [LoomDocEntry] {
        var out: [LoomDocEntry] = []
        out += components.map(componentDoc)
        out += functions.map(functionDoc)
        out += states.map(stateDoc)
        out += types.keys.sorted().compactMap(typeDoc)
        out += enums.keys.sorted().compactMap(enumDoc)
        out += handlers.map(handlerDoc)
        return out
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
