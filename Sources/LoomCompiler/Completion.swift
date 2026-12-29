import Foundation
import LoomCore

private final class LoomDocumentSymbolCache {
    private let lock = NSLock()
    private var entry: (symbols: DocumentSymbols, tokens: CompletionTokenSnapshot)?
    private var memberEntry: (probe: String, offset: Int, result: TypeCompletion)?

    func members(for probe: String, at offset: Int) -> TypeCompletion? {
        lock.lock()
        let cached = memberEntry
        lock.unlock()
        guard let cached, cached.offset == offset, LoomCompletion.identical(cached.probe, probe) else { return nil }
        return cached.result
    }

    func storeMembers(_ result: TypeCompletion, for probe: String, at offset: Int) {
        lock.lock()
        memberEntry = (probe, offset, result)
        lock.unlock()
    }

    func symbols(for source: String) -> DocumentSymbols? {
        lock.lock()
        defer { lock.unlock() }

        if let entry, LoomCompletion.identical(entry.symbols.source, source) { return entry.symbols }
        let tokens = CompletionTokenSnapshot.scan(source, previousSource: entry?.symbols.source, previous: entry?.tokens)
        let symbols = DocumentSymbols.scan(source, snapshot: tokens)
        entry = (symbols, tokens)
        return symbols
    }
}

public struct LoomCompletionData {
    private var documentSymbolCache: LoomDocumentSymbolCache?
    package var indexScope: LoomCompletionScope?

    public var prelude: String? {
        didSet { resetDocumentCache() }
    }
    public var colorTokens, fontStyles, images: [String]
    public var localizationKeys: [String]
    public var moduleResolver: LoomModuleResolver?
    public var sourceID: String? {
        didSet { resetDocumentCache() }
    }
    public var libraries: [LoomLibrary] = LoomLibraries.standard.libraries.values.sorted { $0.name < $1.name } {
        didSet { resetDocumentCache() }
    }
    public var trust: LoomTrust = .app {
        didSet { resetDocumentCache() }
    }
    public var grantedPermissions: Set<String>?
    public var pluginExtensionPoints: [LoomDocEntry] = []
    public var hints: LoomCompletionHints = LoomHostProfile.current.tooling.completion

    public init(prelude: String? = nil, colorTokens: [String] = [], fontStyles: [String] = [], images: [String] = [], localizationKeys: [String] = [], libraries: [LoomLibrary]? = nil, trust: LoomTrust = .app, grantedPermissions: Set<String>? = nil) {
        (self.prelude, self.colorTokens, self.fontStyles) = (prelude, colorTokens, fontStyles)
        (self.images, self.localizationKeys) = (images, localizationKeys)
        if let libraries { self.libraries = libraries }
        (self.trust, self.grantedPermissions) = (trust, grantedPermissions)
    }

    package var cachesDocumentSymbols: Bool { documentSymbolCache != nil }

    package mutating func enableDocumentSymbolCaching() {
        documentSymbolCache = LoomDocumentSymbolCache()
    }

    private mutating func resetDocumentCache() {
        if documentSymbolCache != nil { enableDocumentSymbolCaching() }
    }

    func typedMembers(for probe: String, at offset: Int, resolve: (_ resources: ((String) -> String?)?) -> TypeCompletion?) -> TypeCompletion? {
        guard let documentSymbolCache, moduleResolver == nil, probe.utf8.count <= LoomRuntimeLimits.sourceBytes else { return resolve(nil) }
        if let result = documentSymbolCache.members(for: probe, at: offset) { return result }
        var usedResource = false
        let result = resolve { _ in
            usedResource = true
            return nil
        }
        if let result, !usedResource { documentSymbolCache.storeMembers(result, for: probe, at: offset) }
        return result
    }

    func documentSymbols(for source: String) -> DocumentSymbols {
        documentSymbolCache?.symbols(for: source) ?? DocumentSymbols.scan(source)
    }


}

public enum LoomCompletion {
    public static func complete(_ source: String, cursor: Int, data: LoomCompletionData) -> (range: NSRange, items: [LoomCompletionItem]) {
        EditorRequest("complete", source, cursor, data)?.completion() ?? (NSRange(location: max(0, min(cursor, source.utf16.count)), length: 0), [])
    }

    package static func isIdentScalar(_ scalar: Unicode.Scalar) -> Bool {
        CharacterSet.alphanumerics.contains(scalar) || scalar == "_"
    }

    private enum CursorContext: UInt8 {
        case code
        case string
        case comment
    }

    private static func cursorContext(_ source: String, _ cursor: Int) -> CursorContext {
        var result = symbolQuery("context", [.string(source), .int(cursor)])
        return result.byte().flatMap(CursorContext.init(rawValue:)) ?? .code
    }

    public static func signature(_ source: String, cursor: Int, data: LoomCompletionData) -> String? {
        guard var request = EditorRequest("compact", source, cursor, data) else { return nil }
        return request.reader.text()
    }

    public static func signatureHelp(_ source: String, cursor: Int, data: LoomCompletionData) -> LoomSignatureHelp? {
        guard let request = EditorRequest("signature", source, cursor, data) else { return nil }
        var input = request.reader
        guard let index = input.count(), let doc = request.entry(&input) else { return nil }
        return LoomSignatureHelp(name: doc.qualifiedName, signature: doc.signature, parameters: doc.parameters,
                                 activeParameter: Int(Int32(truncatingIfNeeded: index)), summary: doc.summary, doc: doc)
    }

    public static func documentation(_ source: String, at cursor: Int, data: LoomCompletionData) -> (range: NSRange, doc: LoomDocEntry)? {
        guard let request = EditorRequest("documentation", source, cursor, data) else { return nil }
        var input = request.reader
        guard let range = input.symbolRange(), let doc = request.entry(&input) else { return nil }
        return (range, doc)
    }

    public static func browserSections(source: String, data: LoomCompletionData, query: String = "", filter: LoomBrowserFilter = .all) -> [LoomBrowserSection] {
        var search = LoomBrowserSearch()
        return browserSections(source: source, data: data, query: query, filter: filter, search: &search)
    }

    package static func browserSections(source: String, data: LoomCompletionData, query: String, filter: LoomBrowserFilter, search: inout LoomBrowserSearch) -> [LoomBrowserSection] {
        let index = LoomCompletionIndex.shared(for: data)
        let symbols = data.documentSymbols(for: source)
        let documentEntries = filter == .all ? symbols.allDocEntries() : []
        let moduleEntries = filter == .all ? browserModuleEntries(source, data: data) : []
        return index.browserSections(trust: data.trust, importedLibraries: symbols.importedLibraries, documentEntries: documentEntries, moduleEntries: moduleEntries, pluginExtensionPoints: data.pluginExtensionPoints, query: query, filter: filter, search: &search)
    }
}

extension LoomCompletionData {
    package func completionEdit(for item: LoomCompletionItem, in source: String, prefix: NSRange) -> (NSRange, String) {
        let original = (prefix, item.insert)
        guard prefix.location >= 0, prefix.length >= 0, prefix.location <= source.utf16.count - prefix.length,
              let doc = documentSymbols(for: source).document else { return original }
        let args: [Value] = [.int(prefix.location), .int(NSMaxRange(prefix)), .string(item.label), .string(item.insert),
                             .string(item.kind.rawValue), .bool(item.retriggerCompletion)]
        var input = symbolQuery("edit", args, in: doc)
        guard let range = input.symbolRange(), let insert = input.text() else { return original }
        return (range, insert)
    }
}

extension LoomCompletion {
    package static func imports(_ library: String, in source: String) -> Bool {
        guard source.contains("import") else { return false }
        return DocumentSymbols.scan(source).importedLibraries.contains(library)
    }

    public static func isInString(_ source: String, at cursor: Int) -> Bool {
        cursorContext(source, max(0, min(cursor, source.utf16.count))) == .string
    }

    static func identical(_ a: String, _ b: String) -> Bool {
        #if canImport(ObjectiveC)
        return LoomCompiler.identicalSource(a, b)
        #else
        return LoomText.identical(a, b)
        #endif
    }
}
