import CLoomBridge
import Foundation
import LoomBridge
import LoomCore

enum Documentation {
    static func request(_ command: String, _ values: [Value] = [], index: LoomBridgeObject? = nil) -> LoomRustReader {
        let bytes = LoomRustPacket(.list([.string(command)] + values)).bytes
        let output = try? withExtendedLifetime(index) { try loom_doc_query(index?.id ?? 0, bytes, bytes.count).bytes() }
        return LoomRustReader(output ?? [])
    }

    static func strings(_ command: String, _ text: String, limit: Int? = nil) -> [String] {
        var result = request(command, [.string(text)] + (limit.map { [.int(max(0, $0))] } ?? []))
        return result.items(minimum: 4) { $0.text() } ?? []
    }
}

public enum LoomDocText {
    public static func words(_ text: String) -> [String] { tokens(text).map(\.stem) }

    public static func tokens(_ text: String) -> [(raw: String, stem: String)] {
        var data = Documentation.request("tokens", [.string(text)])
        var tokens: [(String, String)] = []
        while let raw = data.text(), let stem = data.text() { tokens.append((raw, stem)) }
        return tokens
    }

    public static func stem(_ word: String) -> String {
        var result = Documentation.request("stem", [.string(word)])
        return result.text() ?? word
    }

    public struct QueryTerm: Equatable {
        public let text: String, weight: Double, phrase: Bool
    }

    public static func queryTerms(_ query: String) -> [QueryTerm] {
        var result = Documentation.request("terms", [.string(query)])
        return result.items(minimum: 13) { input -> QueryTerm? in
            guard let text = input.text(), let weight = input.double(), let phrase = input.byte() else { return nil }
            return QueryTerm(text: text, weight: weight, phrase: phrase != 0)
        } ?? []
    }

    public static func symbols(_ query: String) -> [String] { Documentation.strings("symbols", query) }

    static func trimmed(_ text: String, newlines: Bool = false) -> String {
        func isSpace(_ byte: UInt8) -> Bool { byte == 32 || byte == 9 || newlines && byte >= 10 && byte <= 13 }
        let bytes = text.utf8
        guard let first = bytes.firstIndex(where: { !isSpace($0) }), let last = bytes.lastIndex(where: { !isSpace($0) }) else { return "" }
        guard bytes[first] < 0x80, bytes[last] < 0x80 else { return text.trimmingCharacters(in: newlines ? .whitespacesAndNewlines : .whitespaces) }
        let end = bytes.index(after: last)
        return first == bytes.startIndex && end == bytes.endIndex ? text : String(decoding: bytes[first..<end], as: UTF8.self)
    }

    static func markdownLines(_ text: String) -> UnfoldSequence<String, String.Index?> {
        let bytes = text.utf8
        return sequence(state: bytes.startIndex) { start in
            guard let first = start else { return nil }
            let end = bytes[first...].firstIndex(of: UInt8(ascii: "\n"))
            start = end.map { bytes.index(after: $0) }
            let line = bytes[first..<(end ?? bytes.endIndex)]
            let crlf = end != nil && line.last == UInt8(ascii: "\r")
            return String(decoding: crlf ? line.dropLast() : line, as: UTF8.self)
        }
    }

    public static func excerpt(_ text: String, matching terms: Set<String>, width: Int = 180) -> String {
        var result = Documentation.request("excerpt", [.string(text), .list(terms.map(Value.string)), .int(max(0, width))])
        return result.text() ?? ""
    }
}

public final class LoomDocIndex {
    public struct Hit {
        public let section: LoomDocSection, score: Double, parts: [Double]
        public let matched: Set<String>
    }

    public let sections: [LoomDocSection]
    private let positions: [String: Int]
    private let index: LoomBridgeObject?

    public init(_ input: [LoomDocSection]) {
        var unique: [LoomDocSection] = []
        var positions: [String: Int] = [:]
        for section in input where positions[section.id] == nil {
            positions[section.id] = unique.count
            unique.append(section)
        }
        self.positions = positions
        sections = unique
        let rows = unique.map { section in
            Value.list([.string(section.id), .string(section.title), .string(section.kind), .string(section.names),
                        .string(section.keywords), .string(section.text), .double(section.prior)])
        }
        let data = LoomRustPacket(.list(rows)).bytes
        index = try? LoomBridgeObject(loom_doc_index(0, data, data.count))
    }

    public func section(_ id: String) -> LoomDocSection? {
        if let position = positions[id] { return sections[position] }
        guard let match = positions.first(where: { $0.key.caseInsensitiveCompare(id) == .orderedSame }) else { return nil }
        return sections[match.value]
    }

    func inspection() -> LoomRustReader { Documentation.request("inspect", index: index) }

    func expansions(_ term: String) -> [(String, Double)] {
        var result = Documentation.request("expand", [.string(term)], index: index)
        return result.items(minimum: 12) { input -> (String, Double)? in
            guard let word = input.text(), let weight = input.double() else { return nil }
            return (word, weight)
        } ?? []
    }

    public func rank(_ query: String, kinds: Set<String>? = nil, limit: Int = 10) -> [Hit] {
        let filter: Value = kinds.map { .list($0.map { .string($0) }) } ?? .null
        var result = Documentation.request("rank", [.string(query), filter, .int(limit)], index: index)
        return result.items(minimum: 20) { input -> Hit? in
            guard let i = input.count(), sections.indices.contains(i), let score = input.double(),
                  let parts = input.items(minimum: 8, { $0.double() }),
                  let matched = input.items(minimum: 4, { $0.text() }) else { return nil }
            return Hit(section: sections[i], score: score, parts: parts, matched: Set(matched))
        } ?? []
    }

    public static func size(_ bytes: Int) -> String {
        var result = Documentation.request("size", [.int(bytes)])
        return result.text() ?? ""
    }

    public func search(_ query: String, kinds: Set<String>? = nil, budget: Int = 6000, maxHits: Int = 8, read: (String) -> String) -> String? {
        let filter: Value = kinds.map { .list($0.map(Value.string)) } ?? .null
        var result = Documentation.request("search", [.string(query), filter, .int(maxHits)], index: index)
        guard let prefix = result.text(), let suffix = result.text(), let previews = result.counts() else { return nil }
        var out = prefix + read("<id>") + suffix
        var shown = false
        for position in previews {
            var preview = Documentation.request("preview", [.int(position), .int(out.utf8.count), .int(budget), .bool(shown)], index: index)
            guard let body = preview.text() else { continue }
            out += body
            if let more = preview.text() { out += read(more) }
            shown = true
        }
        return out
    }

    public static func clip(_ text: String, _ limit: Int) -> String {
        var result = Documentation.request("clip", [.string(text), .int(max(0, limit))])
        return result.text() ?? ""
    }

    public static func pages(_ text: String, limit: Int) -> [String] {
        let pages = Documentation.strings("pages", text, limit: limit)
        return pages.isEmpty ? [""] : pages
    }

    public func read(_ id: String, part: Int = 1, limit: Int = 8000, read: (String, Int) -> String) -> String? {
        guard let section = section(id) else { return nil }
        return Self.page(section.text, id: section.id, title: section.title, part: part, limit: limit, read: read)
    }

    public static func page(_ text: String, id: String, title: String, part: Int, limit: Int, read: (String, Int) -> String) -> String {
        paged("page", [.string(text), .string(id), .string(title)], part: part, limit: limit) { read(id, $0) }
    }

    public static func contents(_ markdown: String, title: String, part: Int, limit: Int, read: (Int) -> String) -> String {
        paged("contents", [.string(markdown), .string(title)], part: part, limit: limit, read: read)
    }

    private static func paged(_ command: String, _ values: [Value], part: Int, limit: Int, read: (Int) -> String) -> String {
        var result = Documentation.request(command, values + [.int(max(0, part)), .int(max(0, limit))])
        guard let body = result.text(), let next = result.count() else { return "" }
        return next == 0 ? body : body + read(next)
    }
}
