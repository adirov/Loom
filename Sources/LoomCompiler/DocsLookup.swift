import Foundation
import LoomCore

extension LoomDocs {
    public static let referencePages = ["state", "language", "layout", "lists", "overlays", "input", "accessibility", "controls", "views", "text", "theme", "surface", "animation", "stdlib"]
    public static let symbolPages = referencePages + ["specialised", "screens", "physics", "scene3d", "glyphs3d", "emitters3d", "game", "audio", "shaders", "metrics", "effect-metrics", "hosting", "hosting-surfaces", "hosting-editor", "hosting-windows"]

    public static var languageReference: String {
        referencePages.compactMap { page($0) }.joined(separator: "\n\n")
    }

    public struct Section: Equatable {
        public var topic: String
        public var level: Int
        public var heading: String
        public var names: [String]
        public var lines: [String]

        public var text: String { (["\(String(repeating: "#", count: level)) \(heading)", ""] + lines).joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines) }
    }

    public static func sections(_ topic: String, markdown: String? = nil) -> [Section] {
        guard let source = markdown ?? page(topic) else { return [] }
        var result = Documentation.request("sections", [.string(source)])
        return result.items(minimum: 16) { input -> Section? in
            guard let level = input.count(), let heading = input.text(),
                  let names = input.items(minimum: 4, { $0.text() }),
                  let lines = input.items(minimum: 4, { $0.text() }) else { return nil }
            return Section(topic: topic, level: level, heading: heading, names: names, lines: lines)
        } ?? []
    }

    public static func headingNames(_ heading: String) -> [String] { Documentation.strings("names", heading) }

    public static let topicLimit = 12000

    public static func bounded(_ topic: String, _ text: String, part: Int = 1) -> String {
        LoomDocIndex.contents(text, title: topic, part: part, limit: topicLimit) { "`loom docs \(topic) \($0)`" }
    }

    public static func lookup(_ query: String, limit: Int = 4000) -> String? {
        lookup(query, limit: limit, generatedTopic: { text($0) })
    }

    package static func lookup(_ query: String, limit: Int = 4000, generatedTopic: (String) -> String?) -> String? {
        let words = queryWords(query)
        guard let first = words.first else { return nil }
        if words.count == 1, let text = page(first) ?? hostPage(first) { return text }
        if first == "search", words.count > 1 {
            let text = words.dropFirst().joined(separator: " ")
            return rankedSearch(text) ?? noMatches(text)
        }
        if first == "grep", words.count > 1 {
            let text = words.dropFirst().joined(separator: " ")
            return grep(text, limit: limit, maxHits: 40, miss: .explain)
        }
        let part = words.count == 2 ? Int(words[1]) : nil
        if words.count == 1 || part != nil {
            if let part {
                let text = generatedTopics.contains(first) ? generatedTopic(first) : page(first) ?? hostPage(first)
                if let text { return bounded(first, text, part: part) }
            }
            if first.contains("/") || first.contains("."), let text = read(first, part: part ?? 1) { return text }
        }
        if pages.contains(first), words.count > 1 { return section(first, words.dropFirst().joined(separator: " "), limit: limit) }
        if words.count > 1, let markdown = hostPage(first) { return section(first, words.dropFirst().joined(separator: " "), markdown: markdown, limit: limit) }
        return symbol(query.trimmingCharacters(in: .whitespaces), limit: limit)
    }

    public static func symbol(_ raw: String, limit: Int = 4000) -> String? {
        var name = raw
        if name.hasPrefix(".") { name.removeFirst() }
        if let paren = name.firstIndex(of: "(") { name = String(name[..<paren]) }
        guard !name.isEmpty else { return nil }
        let all = (pages.filter { symbolPages.contains($0) }).flatMap { sections($0) }.filter { $0.level == 3 }
        var found = all.filter { $0.names.contains(name) }
        if found.isEmpty { found = all.filter { $0.names.contains { $0.caseInsensitiveCompare(name) == .orderedSame } } }
        if found.isEmpty, let key = PropKey.aliases[name] { found = all.filter { $0.names.contains(String(describing: key)) } }
        if found.isEmpty, let row = unavailable(name) { return row }
        if found.isEmpty, !(LoomDocCatalog.stdlibEntries + LoomDocCatalog.keywordEntries + LoomDocCatalog.timerEntries).contains(where: { $0.name == name }) {
            let defined = definitions(name)
            if !defined.isEmpty { return clip(defined.joined(separator: "\n\n"), limit) }
        }
        if found.isEmpty {
            found = all.filter { section in
                let head = section.lines.joined(separator: " ").prefix(400)
                return head.contains("`\(name)`") || head.contains("`\(name)(") || head.contains("`.\(name)(")
            }
        }
        if found.isEmpty {
            let catalog = (LoomDocCatalog.stdlibEntries + LoomDocCatalog.keywordEntries + LoomDocCatalog.timerEntries).filter { $0.name == name }.map { entry in
                ["`\(entry.signature)`", entry.summary, entry.example.map { "Example: `\($0)`" }].compactMap { $0 }.joined(separator: "\n\n")
            }
            let entries = catalog + DocsStdlib.lines(name)
            return entries.isEmpty ? nil : clip(entries.joined(separator: "\n\n"), limit)
        }
        return clip(found.map { "\($0.topic) topic\n\n\($0.text)" }.joined(separator: "\n\n"), limit)
    }

    static let secondaryPages: Set<String> = {
        var reply = Documentation.request("secondary")
        return Set(reply.items(minimum: 4) { $0.text() } ?? [])
    }()

    public static func definitions(_ term: String, maxHits: Int = 4) -> [String] {
        let rows: [Value] = pages.compactMap { name in
            page(name).map { .list([.string(name), .string($0)]) }
        }
        var reply = Documentation.request("definitions", [.string(term), .list(rows), .int(max(0, maxHits))])
        return reply.items(minimum: 4) { $0.text() } ?? []
    }

    public static func section(_ topic: String, _ query: String, markdown: String? = nil, limit: Int = 4000) -> String? {
        guard let source = markdown ?? page(topic) else { return nil }
        var reply = Documentation.request("section", [.string(source), .string(query), .int(max(0, limit))])
        return reply.text()
    }

    public static let unavailableHeading = "What a document cannot see or do"
    public static let swiftUIFormHeading = "SwiftUI names with a Loom form"

    public static func unavailable(_ name: String) -> String? {
        swiftUIRow(name, heading: swiftUIFormHeading, title: "`\(name)` in Loom") ?? swiftUIRow(name, heading: unavailableHeading, title: "Loom has no `\(name)`")
    }

    static func swiftUIRow(_ name: String, heading: String, title: String) -> String? {
        guard let section = sections("start").first(where: { $0.heading == heading }) else { return nil }
        let rows = section.lines.filter { $0.hasPrefix("| ") }
        guard let header = rows.first else { return nil }
        let matched = rows.dropFirst().filter { row in
            let first = row.split(separator: "|", omittingEmptySubsequences: true).first.map(String.init) ?? ""
            return first.contains("`\(name)`") || first.contains("`\(name)(")
        }
        guard !matched.isEmpty else { return nil }
        return (["start topic, \(heading): \(title)", "", header, "|---|---|"] + matched).joined(separator: "\n")
    }

    static var searchTopics: [(topic: String, text: String)] {
        let host = hostTopics.compactMap { topic in hostPage(topic).map { (topic, $0) } }
        return pages.map { ($0, page($0) ?? "") } + [("libraries", text("libraries") ?? "")] + host
    }

    private static func queryWords(_ text: String) -> [String] {
        var reply = Documentation.request("queryWords", [.string(text)])
        return reply.items(minimum: 4) { $0.text() } ?? []
    }

    public static func search(_ text: String, limit: Int = 4000, maxHits: Int = 40) -> String? {
        grep(text, limit: limit, maxHits: maxHits, miss: .silent)
    }

    private enum Miss: Int { case silent, explain, only }

    private static func grep(_ text: String, limit: Int, maxHits: Int, miss: Miss) -> String? {
        let sources = queryWords(text).count > (miss == .only ? 1 : 0) ? searchTopics : []
        let rows: [Value] = sources.map { .list([.string($0.topic), .string($0.text)]) }
        var reply = Documentation.request("grep", [.string(text), .list(topics.map(Value.string)), .list(rows),
                                                   .int(max(0, limit)), .int(max(0, maxHits)), .int(miss.rawValue)])
        return reply.text()
    }

    public static func noMatches(_ text: String) -> String {
        grep(text, limit: 0, maxHits: 0, miss: .only) ?? ""
    }

    static func headingLevel(_ line: String) -> Int? {
        let hashes = line.prefix { $0 == "#" }.count
        guard (1...4).contains(hashes), line.dropFirst(hashes).first == " " else { return nil }
        return hashes
    }

    static func clip(_ text: String, _ limit: Int) -> String {
        guard limit > 0 else { return "" }
        guard text.utf8.count > limit else { return text }
        var reply = Documentation.request("shorten", [.string(text), .int(limit)])
        return reply.text() ?? ""
    }
}

enum DocsStdlib {
    static func lines(_ name: String, in page: String? = LoomDocs.page("stdlib")) -> [String] {
        guard let text = page else { return [] }
        let pattern = "`\(name)("
        let alt = "`\(name)`"
        return LoomDocText.markdownLines(text).filter { $0.contains(pattern) || $0.contains(alt) }.map { "stdlib topic: " + $0.trimmingCharacters(in: .whitespaces) }
    }
}
