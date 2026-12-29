import Foundation
import LoomCore

extension LoomDocs {
    public static func slug(_ text: String) -> String {
        var data = Documentation.request("slug", [.string(text)])
        return data.text() ?? ""
    }

    public static func markdownSections(_ markdown: String, id base: String, topic: String, kind: String, maxBytes: Int = 4000, prior: Double = 1) -> [LoomDocSection] {
        var data = Documentation.request("markdown", [.string(markdown), .string(base), .string(topic), .string(kind), .int(maxBytes), .double(prior)])
        return data.items(minimum: 32) { input -> LoomDocSection? in
            guard let id = input.text(), let title = input.text(), let kind = input.text(), let names = input.text(),
                  let keywords = input.text(), let text = input.text(), let prior = input.double() else { return nil }
            return LoomDocSection(id: id, title: title, kind: kind, names: names, keywords: keywords, text: text, prior: prior)
        } ?? []
    }

    static func chunked(_ text: String, maxBytes: Int) -> [String] {
        Documentation.strings("chunks", text, limit: maxBytes)
    }

    static var catalogNames: Set<String> {
        Set(LoomDocCatalog.languageViewDocs.keys).union(LoomDocCatalog.languageModifierDocs.keys)
    }

    public static func pageSections(_ topics: [String] = pages) -> [LoomDocSection] {
        let covered = catalogNames
        var out: [LoomDocSection] = []
        for topic in topics {
            guard let text = page(topic) else { continue }
            let prior = secondaryPages.contains(topic) ? 0.85 : 1
            for section in markdownSections(text, id: topic, topic: topic, kind: "language", prior: prior) {
                let names = section.names.split(separator: " ").map(String.init)
                if !names.isEmpty, names.allSatisfy({ covered.contains($0) || covered.contains("." + $0) }), !section.id.contains("#") { continue }
                out.append(section)
            }
        }
        return out
    }

    public static func entryText(_ entry: LoomDocEntry, maxBytes: Int = 4000) -> String {
        var lines = ["`\(entry.signature)`", "", entry.summary]
        if !entry.parameters.isEmpty {
            lines.append("")
            for parameter in entry.parameters {
                var line = "- \(parameter.name)"
                if let type = parameter.type { line += ": \(type)" }
                if let value = parameter.defaultValue { line += " = \(value)" }
                if let summary = parameter.summary { line += " — \(summary)" }
                lines.append(line)
            }
        }
        if let example = entry.example { lines += ["", "Example: `\(example)`"] }
        if let permission = entry.permission { lines += ["", "Permission: \(permission)"] }
        if entry.detail != entry.summary, !entry.detail.isEmpty { lines += ["", entry.detail] }
        return LoomDocIndex.clip(lines.joined(separator: "\n"), maxBytes)
    }

    public static func catalogSections() -> [LoomDocSection] {
        var out: [LoomDocSection] = []
        let groups: [(String, [LoomDocEntry])] = [
            ("view", LoomDocCatalog.viewEntries), ("modifier", LoomDocCatalog.modifierEntries), ("function", LoomDocCatalog.stdlibEntries),
            ("timer", LoomDocCatalog.timerEntries), ("keyword", LoomDocCatalog.keywordEntries), ("type", LoomDocCatalog.builtinTypeEntries)
        ]
        for (kind, entries) in groups {
            for entry in entries {
                let title = kind == "modifier" ? ".\(entry.name) modifier" : "\(entry.name) \(kind)"
                out.append(LoomDocSection(id: "\(kind)/\(entry.name)", title: title, kind: kind, names: entry.name,
                                          keywords: entry.category, text: entryText(entry)))
            }
        }
        return out
    }

    public static func librarySections(_ libraries: LoomLibraries, skip: Set<String> = [], kind: String = "library") -> [LoomDocSection] {
        var out: [LoomDocSection] = []
        let prior = functionPrior
        for library in libraries.libraries.values.sorted(by: { $0.name < $1.name }) where !skip.contains(library.name) {
            var overview = ["# \(library.name) library", "", library.summary, "", "Use with `import \(library.name)`.", ""]
            for function in library.functions { overview.append("- `\(function.signature)` — \(function.summary)") }
            out.append(LoomDocSection(id: "library/\(library.name)", title: "\(library.name) library", kind: kind, names: library.name,
                                      keywords: library.summary, text: LoomDocIndex.clip(overview.joined(separator: "\n"), 4000), prior: 0.9))
            for function in library.functions {
                let full = function.signature.hasPrefix(library.name + ".") ? function.signature : library.name + "." + function.signature
                let qualified = qualifiedName(library.name, function.name)
                let kindName = function.kind == .pure ? "value" : function.kind.name
                var text = ["`\(full)`", "", function.summary, "", "Kind: \(kindName). Access: \(function.access.name). Library: \(library.name) (`import \(library.name)`)."]
                if let permission = LoomDocCatalog.extractPermission(from: function) { text.append("Permission: \(permission).") }
                let names = function.name == qualified ? qualified : "\(qualified) \(function.name)"
                out.append(LoomDocSection(id: "library/\(qualified)", title: qualified, kind: kind,
                                          names: names, keywords: library.name + " " + firstSentence(function.summary), text: text.joined(separator: "\n"),
                                          prior: prior?(library.name, qualified) ?? 1))
            }
        }
        return out
    }

    public static var functionPrior: ((_ library: String, _ qualifiedName: String) -> Double)? {
        get { indexLock.lock(); defer { indexLock.unlock() }; return storedFunctionPrior }
        set { indexLock.lock(); storedFunctionPrior = newValue; cachedIndex = nil; indexLock.unlock() }
    }

    static var storedFunctionPrior: ((String, String) -> Double)?

    static func firstSentence(_ text: String) -> String {
        guard let end = text.range(of: ". ") else { return text }
        return String(text[..<end.lowerBound])
    }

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
