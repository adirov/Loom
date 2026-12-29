import CLoomBridge
import LoomBridge
import Foundation
import LoomCore

struct CompletionTokenSnapshot {
    let tokens: [Token]
    private let restartPoints: [Lexer.RestartPoint]

    static func scan(_ source: String, previousSource: String? = nil, previous: Self? = nil) -> Self {
        if let previousSource, let previous, let updated = previous.updated(from: previousSource, to: source) { return updated }

        var lexer = Lexer(source, recordRestartPoints: true)
        do {
            let tokens = try lexer.tokens()
            return Self(tokens: tokens, restartPoints: lexer.restartPoints ?? [])
        } catch {
            return Self(tokens: LoomSyntax.lexerPartial(source), restartPoints: [])
        }
    }

    private func updated(from previousSource: String, to source: String) -> Self? {
        guard !restartPoints.isEmpty else { return nil }
        let old = Array(previousSource.utf8), new = Array(source.utf8), shorter = min(old.count, new.count)
        var prefix = 0
        while prefix < shorter, old[prefix] == new[prefix] { prefix += 1 }
        while prefix > 0, Self.continues(old, at: prefix) || Self.continues(new, at: prefix) { prefix -= 1 }
        var suffix = 0
        while suffix < shorter - prefix, old[old.count - 1 - suffix] == new[new.count - 1 - suffix] { suffix += 1 }
        while suffix > 0, Self.continues(old, at: old.count - suffix) { suffix -= 1 }
        let start = Self.length(new[..<prefix]), end = start + Self.length(old[prefix..<(old.count - suffix)])
        guard let first = restartPoints.lastIndex(where: { $0.offset <= start }), let from = Self.index(restartPoints[first].offset, in: source) else { return nil }
        let point = restartPoints[first], delta = Self.length(new[prefix..<(new.count - suffix)]) - (end - start)
        var next = restartPoints.firstIndex { $0.offset > end } ?? restartPoints.count, step = 1
        while true {
            let last = next < restartPoints.count ? restartPoints[next] : nil
            guard let to = last.map({ Self.index($0.offset + delta, in: source) }) ?? source.endIndex else { return nil }
            var lexer = Lexer(source[from..<to], offsetBase: point.offset, line: point.line, recordRestartPoints: true)
            if let changed = try? lexer.tokens(), lexer.unclosedComment == nil || last == nil {
                return replacing(first, with: changed, lexer.restartPoints, upTo: last.map { (next, $0, delta, lexer.line - $0.line) })
            }
            if last == nil { return Self(tokens: LoomSyntax.lexerPartial(source), restartPoints: []) }
            (next, step) = (min(restartPoints.count, next + step), step * 4)
        }
    }

    private func replacing(_ first: Int, with changed: [Token], _ added: [Lexer.RestartPoint]?, upTo last: (index: Int, point: Lexer.RestartPoint, delta: Int, lines: Int)?) -> Self {
        let point = restartPoints[first]
        var tokens: [Token] = []
        tokens.reserveCapacity(point.tokenIndex + changed.count + (last.map { self.tokens.count - $0.point.tokenIndex } ?? 0))
        tokens.append(contentsOf: self.tokens.prefix(point.tokenIndex))
        tokens.append(contentsOf: last == nil ? changed[...] : changed.dropLast())
        guard let added else { return Self(tokens: tokens, restartPoints: []) }
        var points = Array(restartPoints.prefix(first + 1))
        for next in added where last.map({ next.offset < $0.point.offset + $0.delta }) ?? true {
            points.append(Lexer.RestartPoint(offset: next.offset, line: next.line, tokenIndex: point.tokenIndex + next.tokenIndex))
        }
        if let last {
            let moved = tokens.count - last.point.tokenIndex
            if last.delta == 0, last.lines == 0 {
                tokens.append(contentsOf: self.tokens[last.point.tokenIndex...])
            } else {
                for token in self.tokens[last.point.tokenIndex...] { tokens.append(token.moved(by: last.delta, lines: last.lines)) }
            }
            for next in restartPoints[last.index...] {
                points.append(Lexer.RestartPoint(offset: next.offset + last.delta, line: next.line + last.lines, tokenIndex: next.tokenIndex + moved))
            }
        }
        return Self(tokens: tokens, restartPoints: points)
    }

    private static func continues(_ bytes: [UInt8], at index: Int) -> Bool { index < bytes.count && bytes[index] & 0xC0 == 0x80 }

    private static func length(_ bytes: ArraySlice<UInt8>) -> Int {
        var length = 0
        for byte in bytes { length += (byte & 0xC0 == 0x80 ? 0 : 1) + (byte >= 0xF0 ? 1 : 0) }
        return length
    }

    private static func index(_ offset: Int, in source: String) -> String.Index? {
        String.Index(source.utf16.index(source.utf16.startIndex, offsetBy: offset), within: source)
    }
}

private extension Token {
    func moved(by offset: Int, lines: Int) -> Token {
        func moved(_ location: Location) -> Location { Location(line: location.line + lines, column: location.column, offset: location.offset + offset) }
        var token = self
        token.loc = moved(loc)
        token.end += offset
        if contentLine != 0 { token.contentLine += lines }
        if !interpolations.isEmpty { token.interpolations = interpolations.map(moved) }
        return token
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

    private let document: LoomBridgeObject?
    let source: String, tokens: [Token], importedLibraries: Set<String>
    let moduleAliases: [String: String], states: [StateInfo]
    let functions: [FunctionInfo], components: [ComponentInfo], handlers: [HandlerInfo]
    let types: [String: (fields: [(String, String)], range: NSRange)]
    let enums: [String: (cases: [String], range: NSRange)], locals: [LocalInfo]

    static func scan(_ source: String, tokens cachedTokens: [Token]? = nil) -> DocumentSymbols {
        DocumentSymbols(source: source, tokens: cachedTokens)
    }

    private init(source: String, tokens cached: [Token]?) {
        self.source = source
        if let cached { tokens = cached }
        else {
            var lexer = Lexer(source)
            tokens = (try? lexer.tokens()) ?? LoomSyntax.lexerPartial(source)
        }
        let bytes = Array(source.utf8)
        document = try? LoomBridgeObject(loom_compiler_symbols(0, bytes, bytes.count))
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
    private static func mayCheckTypes(_ tokens: [Token]) -> Bool {
        guard tokens.last?.kind == .eof else { return true }
        var inFunctionHeader = false
        for i in tokens.indices.dropLast() {
            switch tokens[i].kind {
            case .ident("type"), .ident("enum"):
                if case .ident = tokens[i + 1].kind { return true }
            case .ident("import"), .ident("from"):
                if case .string = tokens[i + 1].kind { return true }
            case .ident("state"), .ident("var"), .ident("let"):
                if i + 2 < tokens.count, tokens[i + 2].kind == .symbol(":") { return true }
            case .ident("func"): inFunctionHeader = true
            case .symbol(")"): inFunctionHeader = false
            case .symbol(":"), .symbol("<"):
                if inFunctionHeader { return true }
            case .symbol("->"): return true
            default: break
            }
        }
        return false
    }

    static func typedMembers(_ source: String, replacing range: NSRange, data: LoomCompletionData, tokens: [Token] = []) -> [LoomCompletionItem]? {
        guard source.contains("type") || source.contains("enum") else { return nil }
        if data.moduleResolver == nil, data.prelude == nil, !mayCheckTypes(tokens) { return nil }
        let ns = source as NSString
        var nameEnd = NSMaxRange(range)
        while nameEnd < ns.length, let scalar = Unicode.Scalar(ns.character(at: nameEnd)), isIdentScalar(scalar) { nameEnd += 1 }
        let name = NSRange(location: range.location, length: nameEnd - range.location)
        let probe = ns.replacingCharacters(in: name, with: TypeCompletion.marker)
        let resolved = data.typedMembers(for: probe, at: range.location) { resources in
            resolveTypedMembers(probe, source: ns, offset: range.location, data: data, resources: resources)
        }
        guard let result = resolved else { return nil }
        return result.fields.map { name, detail in
            let kind: LoomCompletionItem.Kind = result.isEnum ? .enumCase : .field
            let entry = LoomDocEntry(name: name, qualifiedName: name, category: result.isEnum ? "Enum" : "Record Field", kind: result.isEnum ? .enumCase : .field, signature: result.isEnum ? ".\(name)" : "\(name): \(detail)", returnType: result.isEnum ? nil : detail, summary: result.isEnum ? "Case \(name) of \(detail)." : "Field \(name): \(detail).")
            return LoomCompletionItem(label: name, insert: name, detail: detail, kind: kind, signature: entry.signature, summary: entry.summary, doc: entry)
        }
    }

    private static func resolveTypedMembers(_ probe: String, source: NSString, offset: Int, data: LoomCompletionData, resources: ((String) -> String?)?) -> TypeCompletion? {
        let libraries = LoomLibraries(data.libraries)
        func complete(_ text: String) -> TypeCompletion? {
            do {
                _ = try LoomCompiler.compile(text, prelude: data.prelude, libraries: libraries, trust: data.trust, resources: resources, modules: data.moduleResolver, sourceID: data.sourceID)
                return nil
            } catch let result as TypeCompletion {
                return result
            } catch {
                return nil
            }
        }
        if let exact = complete(probe) { return exact }
        let prefix = source.substring(to: offset) + TypeCompletion.marker
        var lexer = Lexer(prefix)
        guard let tokens = try? lexer.tokens() else { return nil }
        var closers: [String] = []
        var openConditionals = [0]
        for (i, token) in tokens.enumerated() {
            switch token.kind {
            case .symbol("("), .symbol("["), .symbol("{"):
                closers.append(token.kind == .symbol("(") ? ")" : token.kind == .symbol("[") ? "]" : "}")
                openConditionals.append(0)
            case .symbol(")"), .symbol("]"), .symbol("}"):
                if !closers.isEmpty {
                    closers.removeLast()
                    openConditionals.removeLast()
                }
            case .symbol("?") where i + 1 < tokens.count && startsConditionalValue(tokens[i + 1], after: token):
                openConditionals[openConditionals.count - 1] += 1
            case .symbol(":"):
                openConditionals[openConditionals.count - 1] = max(0, openConditionals[openConditionals.count - 1] - 1)
            default: break
            }
        }
        let end = closers.reversed().joined()
        if let typed = complete(prefix + end) { return typed }
        guard let open = openConditionals.last, open > 0 else { return nil }
        return complete(prefix + String(repeating: " : nil", count: open) + end)
    }

    private static func startsConditionalValue(_ token: Token, after question: Token) -> Bool {
        switch token.kind {
        case .ident: return token.loc.line == question.loc.line
        case .number, .string: return true
        case let .symbol(symbol): return [".", "(", "[", "-", "!"].contains(symbol)
        case .eof: return false
        }
    }

    private static func importTokens(_ symbols: DocumentSymbols) -> [Token] {
        guard symbols.source.contains("import") else { return [] }
        if symbols.tokens.last?.kind == .eof { return symbols.tokens }
        var lexer = Lexer(symbols.source)
        return (try? lexer.tokens()) ?? lexer.produced
    }

    static func moduleMembers(_ symbols: DocumentSymbols, alias: String, data: LoomCompletionData) -> [LoomCompletionItem]? {
        guard !alias.isEmpty else { return nil }
        let tokens = importTokens(symbols)
        for i in tokens.indices.dropLast(3) where tokens[i].kind == .ident("import") {
            guard tokens[i + 1].kind == .ident(alias), tokens[i + 2].kind == .ident("from"),
                  let path = moduleImportPath(tokens[i + 3]) else { continue }
            return loadModuleItems(path: path, alias: alias, resolve: data.moduleResolver, sourceID: data.sourceID)
        }
        return nil
    }

    static func unaliasedModuleItems(_ symbols: DocumentSymbols, data: LoomCompletionData) -> [LoomCompletionItem] {
        let tokens = importTokens(symbols)
        var out: [LoomCompletionItem] = []
        for i in tokens.indices.dropLast() where tokens[i].kind == .ident("import") {
            guard let path = moduleImportPath(tokens[i + 1]) else { continue }
            out += loadModuleItems(path: path, alias: nil, resolve: data.moduleResolver, sourceID: data.sourceID)
        }
        return out
    }

    static func browserModuleEntries(_ symbols: DocumentSymbols, data: LoomCompletionData) -> [LoomDocEntry] {
        let tokens = importTokens(symbols)
        var unaliasedPaths: [String] = []
        var pathsByAlias: [String: String] = [:]
        for i in tokens.indices.dropLast() where tokens[i].kind == .ident("import") {
            if let path = moduleImportPath(tokens[i + 1]) {
                unaliasedPaths.append(path)
            } else if i + 3 < tokens.count, case let .ident(alias) = tokens[i + 1].kind,
                      !alias.isEmpty, symbols.moduleAliases[alias] != nil, pathsByAlias[alias] == nil,
                      tokens[i + 2].kind == .ident("from"), let path = moduleImportPath(tokens[i + 3]) {
                pathsByAlias[alias] = path
            }
        }
        var entries = unaliasedPaths.flatMap { loadModuleItems(path: $0, alias: nil, resolve: data.moduleResolver, sourceID: data.sourceID).compactMap(\.doc) }
        for alias in pathsByAlias.keys.sorted() {
            if let path = pathsByAlias[alias] {
                entries += loadModuleItems(path: path, alias: alias, resolve: data.moduleResolver, sourceID: data.sourceID).compactMap(\.doc)
            }
        }
        return entries
    }

    private static func moduleImportPath(_ token: Token) -> String? {
        guard case let .string(path) = token.kind, path.utf8.count <= 512 else { return nil }
        if LoomBuiltinModules.names.contains(path) || LoomBuiltinModules.isBuiltin(path) { return path }
        guard (path.hasPrefix("./") || path.hasPrefix("../")), path.hasSuffix(".loom") else { return nil }
        return path
    }

    private static func loadModuleItems(path: String, alias: String?, resolve: LoomModuleResolver?, sourceID: String?) -> [LoomCompletionItem] {
        guard let module = try? LoomBuiltinModules.source(path) ?? resolve?(path, sourceID),
              module.text.utf8.count <= LoomRuntimeLimits.sourceBytes,
              let exports = try? CompilerReply.request(["operation": "exports", "source": module.text]).exports else { return [] }
        let prefix = alias.map { "\($0)." } ?? ""
        return exports.map { symbol -> LoomCompletionItem in
            let name = symbol.name, constant = symbol.kind == "constant", function = symbol.kind == "function"
            let kind: LoomCompletionItem.Kind = constant ? .value : function ? .pure : .component
            let params = symbol.parameters.map { LoomParameterDoc(name: $0.name, type: $0.type, optional: $0.optional) }
            let args = params.map { "\($0.name): " }.joined(separator: ", ")
            let insert = constant ? name : "\(name)(\(args))"
            var sig = constant ? "let \(prefix)\(name)" : "\(prefix)\(name)(\(params.map(\.displayLabel).joined(separator: ", ")))"
            if let result = symbol.result { sig += " -> " + result }
            let doc = LoomDocEntry(name: name, qualifiedName: prefix + name, category: "Module · \(path)", kind: constant ? .value : function ? .pure : .component,
                                   signature: sig, parameters: params, returnType: symbol.result, summary: "\(symbol.kind.capitalized) exported from \(path).",
                                   insertTemplate: prefix + insert, sourceLocation: .module(path: path, symbol: name))
            return LoomCompletionItem(label: name, insert: insert, detail: function ? sig : symbol.kind, kind: kind, signature: sig, summary: doc.summary, doc: doc)
        }.sorted { $0.label < $1.label }
    }

    static func slotNames(_ source: String) -> [LoomCompletionItem] {
        var lexer = Lexer(source)
        let tokens = (try? lexer.tokens()) ?? lexer.produced
        var names: Set<String> = ["content"]
        for i in tokens.indices.dropLast() where tokens[i].kind == .ident("slot") {
            if case let .ident(name) = tokens[i + 1].kind { names.insert(name) }
        }
        return names.sorted().map { name in
            let doc = LoomDocEntry(name: name, qualifiedName: "slot \(name)", category: "Slots", kind: .keyword, signature: "slot \(name)", summary: "Named component content slot.")
            return LoomCompletionItem(label: name, insert: name, detail: "content slot", kind: .keyword, signature: doc.signature, summary: doc.summary, doc: doc)
        }
    }
}

struct ModuleExport: Decodable {
    struct Parameter: Decodable { let name: String, type: String?, optional: Bool }
    let name: String, kind: String, parameters: [Parameter], result: String?
}
