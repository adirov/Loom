import CLoomBridge
import Foundation
import LoomCore
import LoomBridge

package struct LoomBrowserSearch {
    package init() {}
}

package final class LoomCompletionSession {
    package init() { LoomCompletionIndex.beginSession() }
    deinit { LoomCompletionIndex.endSession() }
}

package final class LoomCompletionScope {
    package init() { LoomCompletionIndex.observeMemoryPressure() }
    deinit { LoomCompletionIndex.purge(owner: ObjectIdentifier(self)) }
}

final class LoomCompletionIndex {
    struct SearchLabel {
        let name, lowercase, initials: String

        init(_ name: String) {
            var input = symbolQuery("search", [.string(name)])
            self.name = name
            self.lowercase = input.text() ?? ""
            self.initials = input.text() ?? ""
        }
    }

    let editor: LoomBridgeObject?

    private struct CacheKey: Equatable {
        let trust: LoomTrust, grants: Set<String>?, points: [LoomDocEntry]
        let owner: ObjectIdentifier?, libraries: [LoomLibrary], prelude: LoomDocCatalog.Prelude?
        let colors, fonts, images: [String]
        let localizationKeys: [String], hints: LoomCompletionHints

        init(_ data: LoomCompletionData) {
            (trust, grants, points) = (data.trust, data.grantedPermissions, data.pluginExtensionPoints)
            owner = data.indexScope.map(ObjectIdentifier.init)
            libraries = data.libraries
            prelude = data.prelude.map(LoomDocCatalog.Prelude.init)
            colors = data.colorTokens
            fonts = data.fontStyles
            images = data.images
            localizationKeys = data.localizationKeys
            hints = data.hints
        }
    }

    private static let cacheLock = NSLock()
    private static var cache: (key: CacheKey, index: LoomCompletionIndex)?
    private static var sessionCount = 0
    #if canImport(Darwin)
    private static let pressure: DispatchSourceMemoryPressure = {
        let source = DispatchSource.makeMemoryPressureSource(eventMask: [.warning, .critical], queue: .global(qos: .utility))
        source.setEventHandler { purge() }
        source.resume()
        return source
    }()
    #endif

    let preludeEntries: [LoomDocEntry]
    private let libraries: [LoomLibrary], hints: LoomCompletionHints
    private let docByName: [String: LoomDocEntry], functionDocs: [String: (library: Int, function: Int)]
    private let browserLock = NSLock()
    private var browser: (LoomBridgeObject, [LoomDocEntry])?
    let modifierDocs: [String: LoomDocEntry]

    static var cachedIndex: LoomCompletionIndex? {
        cacheLock.lock()
        defer { cacheLock.unlock() }
        return cache?.index
    }

    static func observeMemoryPressure() {
        #if canImport(Darwin)
        _ = pressure
        #endif
    }

    static func beginSession() {
        observeMemoryPressure()
        cacheLock.lock()
        sessionCount += 1
        cacheLock.unlock()
    }

    static func endSession() {
        cacheLock.lock()
        sessionCount -= 1
        if sessionCount == 0, cache?.key.owner == nil { cache = nil }
        cacheLock.unlock()
    }

    static func purge(owner: ObjectIdentifier? = nil) {
        cacheLock.lock()
        if owner == nil || cache?.key.owner == owner { cache = nil }
        cacheLock.unlock()
    }

    static func shared(for data: LoomCompletionData) -> LoomCompletionIndex {
        let key = CacheKey(data)
        defer { withExtendedLifetime(data.indexScope) {} }
        cacheLock.lock()
        defer { cacheLock.unlock() }
        if let cache, cache.key == key { return cache.index }
        let reusable = cache.flatMap { key.prelude == $0.key.prelude ? $0.index.preludeEntries : nil }
        let shouldCache = sessionCount > 0 || key.owner != nil
        if shouldCache { cache = nil }
        let entries = reusable ?? key.prelude.map(LoomDocCatalog.preludeEntries) ?? []
        let index = LoomCompletionIndex(data: data, preludeEntries: entries)
        if shouldCache { cache = (key, index) }
        return index
    }

    private init(data: LoomCompletionData, preludeEntries: [LoomDocEntry]) {
        editor = data.makeEditorIndex()
        var docs: [String: LoomDocEntry] = [:]
        var modDocs: [String: LoomDocEntry] = [:]

        for entry in LoomDocCatalog.viewEntries { docs[entry.name] = entry }
        for entry in LoomDocCatalog.modifierEntries {
            modDocs[entry.name] = entry
            if docs[entry.name] == nil { docs[entry.name] = entry }
        }
        let extraSpanMods: [(String, String, String)] = [
            ("italic", ".italic()", "Applies italic styling to a Span."),
            ("rounded", ".rounded()", "Uses SF Rounded font design inside a Span."),
            ("code", ".code()", "Styles a Span as inline monospaced code on a rounded fill."),
            ("spoiler", ".spoiler()", "Hides a Span under interactive animated spoiler dust."),
            ("emoji", ".emoji(fileId: string)", "Replaces a Span with an inline custom emoji or animated sticker."),
            ("link", ".link(target: string)", "Makes a Span a clickable link routed to onLink."),
        ]
        for (name, sig, summary) in extraSpanMods {
            let entry = LoomDocEntry(name: name, qualifiedName: ".\(name)", category: "Modifiers · Span", kind: .modifier, signature: sig, summary: summary, example: "Span(\"text\").\(name)()", insertTemplate: "\(name)()", sourceLocation: .languageDoc(topic: "text", section: "Spans"))
            if modDocs[name] == nil { modDocs[name] = entry }
            if docs[name] == nil { docs[name] = entry }
        }
        for entry in LoomDocCatalog.stdlibEntries + LoomDocCatalog.timerEntries + [LoomDocCatalog.cancelTimerEntry] { docs[entry.name] = entry }
        for entry in LoomDocCatalog.builtinTypeEntries + LoomDocCatalog.keywordEntries where docs[entry.name] == nil { docs[entry.name] = entry }
        self.preludeEntries = preludeEntries
        for entry in preludeEntries { docs[entry.name] = entry }

        var functions: [String: (library: Int, function: Int)] = [:]
        for (index, lib) in data.libraries.enumerated() {
            docs[lib.name] = LoomDocCatalog.entries(lib, at: index, editor: editor, function: -2).first
            for (offset, function) in lib.functions.enumerated() { functions[function.name] = (index, offset) }
        }
        libraries = data.libraries
        hints = data.hints
        docByName = docs
        functionDocs = functions
        modifierDocs = modDocs
    }

    func doc(named name: String) -> LoomDocEntry? {
        guard let (index, position) = functionDocs[name] else { return docByName[name] }
        return LoomDocCatalog.entries(libraries[index], at: index, editor: editor, function: position, shapes: hints.recordShapes).first
    }

    private static func metadata(_ entry: LoomDocEntry) -> Value {
        .list([.int(Int(entry.access?.rawValue ?? 0)), .string(entry.name), .string(entry.qualifiedName), .string(entry.category), .string(entry.summary), .string(entry.permission ?? "")])
    }

    private func prepareBrowser(_ points: [LoomDocEntry]) -> (LoomBridgeObject, [LoomDocEntry])? {
        browserLock.lock()
        defer { browserLock.unlock() }
        if let browser { return browser }
        var all: [LoomDocEntry] = []
        func group(_ items: [LoomDocEntry]) -> Value {
            all.append(contentsOf: items)
            return .list(items.map(Self.metadata))
        }
        let language = group(LoomDocCatalog.keywordEntries + LoomDocCatalog.builtinTypeEntries)
        let plugins = group(points)
        let ranks = hints.libraryRanks
        let hosts: [Value] = libraries.enumerated().map { index, library in
            let entries = LoomDocCatalog.entries(library, at: index, editor: editor, shapes: hints.recordShapes)
            return .list([.string(library.name), .int(ranks[library.name] ?? 100), group(entries)])
        }
        let input = LoomRustPacket(.list([language, plugins, .list(hosts), group(preludeEntries), group(LoomDocCatalog.stdlibEntries),
                                          group(LoomDocCatalog.timerEntries + [LoomDocCatalog.cancelTimerEntry]),
                                          group(LoomDocCatalog.viewEntries), group(LoomDocCatalog.modifierEntries)]), compact: true).bytes
        guard let handle = try? LoomBridgeObject(loom_browser(0, input, input.count)) else { return nil }
        browser = (handle, all)
        return browser
    }

    func browserSections(trust: LoomTrust, importedLibraries: Set<String>, documentEntries: [LoomDocEntry], moduleEntries: [LoomDocEntry], pluginExtensionPoints: [LoomDocEntry], query: String, filter: LoomBrowserFilter, search: inout LoomBrowserSearch) -> [LoomBrowserSection] {
        guard let (handle, entries) = prepareBrowser(pluginExtensionPoints) else { return [] }
        let request: [Value] = [.int(Int(trust.rawValue)), .string(filter.rawValue), .string(query), .list(importedLibraries.map(Value.string)),
                                .list(documentEntries.map(Self.metadata)), .list(moduleEntries.map(Self.metadata))]
        let input = LoomRustPacket(.list(request), compact: true).bytes
        let output = try? withExtendedLifetime(handle) { try loom_browser(handle.id, input, input.count).bytes() }
        var reader = LoomRustReader(output ?? [])
        let dynamic = documentEntries + moduleEntries
        return reader.items { r -> LoomBrowserSection? in
            guard let title = r.text() else { return nil }
            let library = r.optionalText()
            guard let imported = r.byte(), let items = r.items(minimum: 4, { row -> LoomDocEntry? in
                guard let i = row.count() else { return nil }
                if i < entries.count { return entries[i] }
                let index = i - entries.count
                return dynamic.indices.contains(index) ? dynamic[index] : nil
            }) else { return nil }
            return LoomBrowserSection(title: title, libraryName: library, imported: imported != 0, items: items)
        } ?? []
    }
}
