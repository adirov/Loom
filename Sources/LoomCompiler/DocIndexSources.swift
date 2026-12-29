import Foundation
import LoomCore

extension LoomDocs {
    public static func slug(_ text: String) -> String {
        var data = Documentation.request("slug", [.string(text)])
        return data.text() ?? ""
    }

    public static func markdownSections(_ markdown: String, id base: String, topic: String, kind: String, maxBytes: Int = 4000, prior: Double = 1) -> [LoomDocSection] {
        sections("markdown", [.string(markdown), .string(base), .string(topic), .string(kind), .int(maxBytes), .double(prior)])
    }

    private static func sections(_ command: String, _ values: [Value]) -> [LoomDocSection] {
        var data = Documentation.request(command, values)
        return data.items(minimum: 32) { input -> LoomDocSection? in
            guard let id = input.text(), let title = input.text(), let kind = input.text(), let names = input.text(),
                  let keywords = input.text(), let text = input.text(), let prior = input.double() else { return nil }
            return LoomDocSection(id: id, title: title, kind: kind, names: names, keywords: keywords, text: text, prior: prior)
        } ?? []
    }

    static func chunked(_ text: String, maxBytes: Int) -> [String] {
        Documentation.strings("chunks", text, limit: maxBytes)
    }

    public static func pageSections(_ topics: [String] = pages) -> [LoomDocSection] {
        let entries = LoomDocCatalog.viewEntries + LoomDocCatalog.modifierEntries
        let pages: [Value] = topics.compactMap { topic in page(topic).map { .list([.string(topic), .string($0)]) } }
        return sections("languagePages", [.list(pages), .list(entries.map { .string($0.qualifiedName) })])
    }

    private static func record(_ entry: LoomDocEntry, kind: String) -> Value {
        let params: [Value] = entry.parameters.map { p in
            .record(["name": .string(p.name), "type": p.type.map(Value.string) ?? .null,
                     "default": p.defaultValue.map(Value.string) ?? .null, "summary": p.summary.map(Value.string) ?? .null])
        }
        return .record(["name": .string(entry.name), "kind": .string(kind), "category": .string(entry.category),
                        "signature": .string(entry.signature), "parameters": .list(params), "summary": .string(entry.summary),
                        "detail": .string(entry.detail), "example": entry.example.map(Value.string) ?? .null,
                        "permission": entry.permission.map(Value.string) ?? .null])
    }

    public static func entryText(_ entry: LoomDocEntry, maxBytes: Int = 4000) -> String {
        var data = Documentation.request("entryText", [record(entry, kind: ""), .int(max(0, maxBytes))])
        return data.text() ?? ""
    }

    public static func catalogSections() -> [LoomDocSection] {
        let groups: [(String, [LoomDocEntry])] = [
            ("view", LoomDocCatalog.viewEntries), ("modifier", LoomDocCatalog.modifierEntries), ("function", LoomDocCatalog.stdlibEntries),
            ("timer", LoomDocCatalog.timerEntries), ("keyword", LoomDocCatalog.keywordEntries), ("type", LoomDocCatalog.builtinTypeEntries)
        ]
        return groups.flatMap { kind, entries in
            sections("catalog", [.list(entries.map { record($0, kind: kind) })])
        }
    }

    static func libraryRecord(_ library: LoomLibrary, prior: ((String, String) -> Double)? = nil) -> Value {
        let functions: [Value] = library.functions.map { f in
            .record(["name": .string(f.name), "signature": .string(f.signature), "summary": .string(f.summary),
                     "access": .string(f.access.name), "kind": .string(f.kind.name), "permission": f.permission.map(Value.string) ?? .null,
                     "sensitive": .bool(f.sensitive != nil), "prior": .double(prior?(library.name, qualifiedName(library.name, f.name)) ?? 1)])
        }
        return .record(["name": .string(library.name), "summary": .string(library.summary), "functions": .list(functions)])
    }

    public static func librarySections(_ libraries: LoomLibraries, skip: Set<String> = [], kind: String = "library") -> [LoomDocSection] {
        let prior = functionPrior
        return libraries.libraries.values.filter { !skip.contains($0.name) }.sorted { $0.name < $1.name }.flatMap { library in
            sections("library", [.string(kind), libraryRecord(library, prior: prior)])
        }
    }

    public static var functionPrior: ((_ library: String, _ qualifiedName: String) -> Double)? {
        get { indexLock.lock(); defer { indexLock.unlock() }; return storedFunctionPrior }
        set { indexLock.lock(); storedFunctionPrior = newValue; cachedIndex = nil; indexLock.unlock() }
    }

    static var storedFunctionPrior: ((String, String) -> Double)?

    public static func qualifiedName(_ library: String, _ function: String) -> String {
        function.hasPrefix(library + ".") ? function : library + "." + function
    }

    public static func engineSections(libraries: LoomLibraries? = nil, skipLibraries: Set<String> = []) -> [LoomDocSection] {
        var out = catalogSections() + pageSections()
        if let libraries { out += librarySections(libraries, skip: skipLibraries) }
        return out
    }

    public static func hostSections() -> [LoomDocSection] {
        var out: [LoomDocSection] = []
        if let prelude = LoomHostProfile.current.preludeDocs {
            out += markdownSections(prelude, id: "prelude", topic: "prelude", kind: "prelude")
        }
        for topic in hostTopics {
            guard let text = hostPage(topic) else { continue }
            out += markdownSections(text, id: topic, topic: topic, kind: topic)
        }
        return out
    }

    public static func repositorySections(root: URL, paths: [String]) -> [LoomDocSection] {
        var files: [String] = []
        let manager = FileManager.default
        for path in paths {
            var directory: ObjCBool = false
            let url = root.appendingPathComponent(path)
            guard manager.fileExists(atPath: url.path, isDirectory: &directory) else { continue }
            if !directory.boolValue {
                files.append(path)
                continue
            }
            guard let walker = manager.enumerator(atPath: url.path) else { continue }
            while let item = walker.nextObject() as? String {
                if item.hasSuffix(".md") { files.append(path + "/" + item) }
            }
        }
        var out: [LoomDocSection] = []
        for file in files.sorted() {
            guard let text = try? String(contentsOf: root.appendingPathComponent(file), encoding: .utf8) else { continue }
            let id = file.hasSuffix(".md") ? String(file.dropLast(3)) : file
            out += markdownSections(text, id: id, topic: id, kind: "repository", prior: 0.7)
        }
        return out
    }

    public static var repositoryRoot: URL? {
        get { indexLock.lock(); defer { indexLock.unlock() }; return storedRoot }
        set { indexLock.lock(); storedRoot = newValue; cachedIndex = nil; indexLock.unlock() }
    }

    static let indexLock = NSLock()
    static var storedRoot: URL?
    static var cachedIndex: (key: String, index: LoomDocIndex)?

    public static var searchIndex: LoomDocIndex {
        let profile = LoomHostProfile.current
        indexLock.lock()
        let root = storedRoot
        let key = profile.name + "|" + (root?.path ?? "") + "|" + profile.docTopics.joined(separator: ",")
        if let cached = cachedIndex, cached.key == key {
            indexLock.unlock()
            return cached.index
        }
        indexLock.unlock()
        var sections = engineSections(libraries: profile.libraries()) + hostSections()
        if let root { sections += repositorySections(root: root, paths: profile.tooling.docSearchPaths) }
        let built = LoomDocIndex(sections)
        indexLock.lock()
        cachedIndex = (key, built)
        indexLock.unlock()
        return built
    }

    public static func rankedSearch(_ query: String, budget: Int = 6000) -> String? {
        searchIndex.search(query, budget: budget) { "`loom docs \($0)`" }
    }

    public static func read(_ id: String, part: Int = 1, limit: Int = 8000) -> String? {
        searchIndex.read(id, part: part, limit: limit) { id, part in "`loom docs \(id) \(part)`" }
    }
}
