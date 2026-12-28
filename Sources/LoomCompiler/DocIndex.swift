import Foundation
import LoomGeometry

public struct LoomDocSection: Equatable {
    public var id: String
    public var title: String
    public var kind: String
    public var names: String
    public var keywords: String
    public var text: String
    public var prior: Double

    public init(id: String, title: String, kind: String, names: String = "", keywords: String = "", text: String, prior: Double = 1) {
        self.id = id
        self.title = title
        self.kind = kind
        self.names = names
        self.keywords = keywords
        self.text = text
        self.prior = prior
    }
}

public enum LoomDocText {
    public static let stopWords: Set<String> = [
        "a", "an", "the", "of", "to", "in", "on", "for", "with", "my", "me", "it", "its", "this", "that", "these", "those",
        "and", "or", "is", "are", "be", "was", "please", "can", "could", "would", "should", "from", "by", "at", "about", "into",
        "what", "who", "how", "when", "where", "which", "why", "let", "just", "also", "there", "them", "their", "any", "so",
        "do", "does", "here", "you", "your", "i", "we", "our", "want", "need", "use", "using", "way", "if", "as", "than", "then",
        "show", "make", "give", "has", "have", "had", "some", "someone"
    ]

    public static let related: [String: [String]] = [
        "latest": ["recent"], "last": ["recent"], "newest": ["recent"],
        "picture": ["image", "photo"], "pic": ["image", "photo"], "icon": ["image"], "avatar": ["image", "photo"],
        "statistic": ["stats"], "analytic": ["stats", "analytics"],
        "admin": ["member"], "moderator": ["member"],
        "online": ["presence"], "offline": ["presence"],
        "ping": ["notify"], "alert": ["notify"], "notice": ["notify"], "notification": ["notify"],
        "texted": ["message"], "wrote": ["message"], "write": ["message"],
        "tldr": ["summarize"], "digest": ["summarize"], "recap": ["summarize"],
        "darker": ["dark", "night", "theme"], "dark": ["night", "theme"],
        "delete": ["remove"], "silence": ["mute"], "quiet": ["mute"],
        "remind": ["schedule"], "reminder": ["schedule"], "daily": ["every"], "hourly": ["every"], "morning": ["every"],
        "beside": ["side"], "dock": ["side"], "today": ["day"], "yesterday": ["day"],
        "across": ["everywhere"], "global": ["everywhere"], "smart": ["ranked"], "relevant": ["ranked"], "most": ["top"],
        "size": ["frame", "width", "height"], "colour": ["color"], "color": ["colour"], "grey": ["gray"], "gray": ["grey"],
        "plugin": ["addon"], "addon": ["plugin"], "header": ["title"], "button": ["action"], "more": ["page", "earlier"],
        "first": ["fps", "pointer"], "mouse": ["pointer"], "cursor": ["pointer"], "memory": ["budget", "limit"],
        "animate": ["animation", "transition"], "row": ["list", "cell"], "spacing": ["padding", "gap"],
        "notify": ["notification"], "unread": ["unseen"], "unseen": ["unread"], "fetch": ["get", "network"],
        "website": ["network", "url", "http"], "web": ["network", "http"], "persist": ["store"], "remember": ["store"],
        "popup": ["modal", "sheet"], "dialog": ["modal", "confirmation", "sheet"], "toast": ["notice"], "shortcut": ["key"]
    ]

    public static func words(_ text: String) -> [String] {
        tokens(text).map(\.stem)
    }

    public static func tokens(_ text: String) -> [(raw: String, stem: String)] {
        var out: [(raw: String, stem: String)] = []
        scanTokens(text) { bytes in
            let word = String(decoding: bytes, as: UTF8.self)
            out.append((word, stem(word)))
        }
        return out
    }

    static func scanTokens(_ text: String, _ found: ([UInt8]) -> Void) {
        var current: [UInt8] = []
        var chain: [UInt8] = []
        var parts = 0
        var previousLower = false
        func emit(_ bytes: [UInt8]) {
            if bytes.count >= 2 { found(bytes) }
        }
        func close(_ separator: UInt8) {
            if current.isEmpty {
                chain.removeAll()
                parts = 0
                return
            }
            emit(current)
            if parts > 0 {
                chain.append(contentsOf: current)
                parts += 1
                emit(chain)
            } else {
                chain = current
                parts = 1
            }
            if separator != 45 {
                chain.removeAll()
                parts = 0
            }
            current.removeAll(keepingCapacity: true)
        }
        for byte in text.utf8 {
            let upper = byte >= 65 && byte <= 90
            let lower = byte >= 97 && byte <= 122
            let digit = byte >= 48 && byte <= 57
            if upper || lower || digit || byte >= 0x80 {
                if upper && previousLower {
                    emit(current)
                    current.removeAll(keepingCapacity: true)
                    chain.removeAll()
                    parts = 0
                }
                current.append(upper ? byte + 32 : byte)
                previousLower = lower || digit
            } else {
                close(byte)
                previousLower = false
            }
        }
        close(0)
    }

    public static func stem(_ word: String) -> String {
        guard word.utf8.count > 3, word.utf8.allSatisfy({ $0 < 0x80 }) else { return word }
        var result = word
        if result.count > 4, result.hasSuffix("ies") {
            result = String(result.dropLast(3)) + "y"
        } else if result.count > 5, result.hasSuffix("ing") {
            result = String(result.dropLast(3))
        } else if result.count > 5, result.hasSuffix("ed") {
            result = String(result.dropLast(2))
        } else if result.count > 4, ["ches", "shes", "sses", "xes"].contains(where: { result.hasSuffix($0) }) {
            result = String(result.dropLast(2))
        } else if result.count > 3, result.hasSuffix("s"), !result.hasSuffix("ss"), !result.hasSuffix("us") {
            result = String(result.dropLast())
        }
        if result.count > 3, let last = result.last, result.dropLast().last == last, !"aeiouls".contains(last) {
            result = String(result.dropLast())
        }
        return result
    }

    public struct QueryTerm: Equatable {
        public let text: String
        public let weight: Double
        public let phrase: Bool
    }

    public static func queryTerms(_ query: String) -> [QueryTerm] {
        var terms: [QueryTerm] = []
        func add(_ text: String, _ weight: Double, _ phrase: Bool) {
            if let index = terms.firstIndex(where: { $0.text == text }) {
                if terms[index].weight < weight { terms[index] = QueryTerm(text: text, weight: weight, phrase: phrase) }
                return
            }
            terms.append(QueryTerm(text: text, weight: weight, phrase: phrase))
        }
        var synonyms: [String] = []
        for token in query.split(whereSeparator: { !($0.isLetter || $0.isNumber) }) {
            let lowered = token.lowercased()
            guard lowered.count >= 2, lowered.first?.isNumber != true else { continue }
            for word in tokens(String(token)) {
                if stopWords.contains(word.stem) || stopWords.contains(lowered) {
                    add(word.stem, 0.2, false)
                } else {
                    add(word.stem, 1, true)
                    synonyms += related[word.raw] ?? related[word.stem] ?? []
                }
            }
        }
        for word in synonyms { add(stem(word), 0.6, false) }
        return terms
    }

    public static func symbols(_ query: String) -> [String] {
        query.split(whereSeparator: { $0 == " " || $0 == "," || $0 == "\n" }).compactMap { piece in
            var name = trimmed(String(piece), marks: symbolMarks)
            while name.hasSuffix(".") { name = trimmed(String(name.dropLast()), marks: symbolMarks) }
            if name.hasPrefix(".") { name.removeFirst() }
            if let paren = name.firstIndex(of: "(") { name = String(name[..<paren]) }
            return name.count >= 2 ? name.lowercased() : nil
        }
    }

    static func withinTypoLimit(_ a: [UInt8], _ b: [UInt8], limit: Int) -> Bool {
        func search(_ fromA: Int, _ fromB: Int, remaining: Int) -> Bool {
            guard abs((a.count - fromA) - (b.count - fromB)) <= remaining else { return false }
            var i = fromA, j = fromB
            while i < a.count, j < b.count, a[i] == b[j] {
                i += 1
                j += 1
            }
            if i == a.count || j == b.count { return true }
            guard remaining > 0 else { return false }
            return search(i + 1, j + 1, remaining: remaining - 1)
                || search(i + 1, j, remaining: remaining - 1)
                || search(i, j + 1, remaining: remaining - 1)
        }
        return search(0, 0, remaining: limit)
    }

    static let symbolMarks = Array("`'\"()[]{}:;?!".utf8)
    static let headingMarks = Array(" `.".utf8)

    static func trimmed(_ text: String, marks: [UInt8]) -> String {
        let bytes = text.utf8
        guard let first = bytes.firstIndex(where: { !marks.contains($0) }), let last = bytes.lastIndex(where: { !marks.contains($0) }) else { return "" }
        return String(decoding: bytes[first...last], as: UTF8.self)
    }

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
        var best = ""
        var bestScore = -1
        var fence = false
        for line in markdownLines(text) {
            if line.hasPrefix("```") { fence.toggle(); continue }
            let trimmed = Self.trimmed(line)
            guard !trimmed.isEmpty, !trimmed.hasPrefix("#"), !trimmed.hasPrefix("|---") else { continue }
            let found = Set(words(trimmed)).intersection(terms).count * 2 - (fence ? 1 : 0)
            if found > bestScore {
                bestScore = found
                best = trimmed
            }
        }
        guard best.count > width else { return best }
        let lowered = best.lowercased()
        var anchor = 0
        for term in terms.sorted() {
            if let range = lowered.range(of: term) {
                anchor = lowered.distance(from: lowered.startIndex, to: range.lowerBound)
                break
            }
        }
        let start = max(0, min(anchor - width / 3, best.count - width))
        let from = best.index(best.startIndex, offsetBy: start)
        let to = best.index(from, offsetBy: width)
        return (start > 0 ? "…" : "") + best[from..<to] + "…"
    }
}

private struct Words {
    private(set) var terms: [String] = []
    private var termIndex: [String: Int] = [:]
    private var spellings: [(bytes: [UInt8], term: Int, isInText: Bool)] = []
    private var slots = [Int32](repeating: -1, count: 1024)
    private var counts: [Int32] = []
    private var fields: [UInt8] = []
    private var touched: [Int] = []

    var forms: [(raw: [UInt8], stem: String)] {
        spellings.compactMap { spelling in
            guard spelling.isInText, spelling.bytes.count >= 5, String(decoding: spelling.bytes, as: UTF8.self) != terms[spelling.term] else { return nil }
            return (spelling.bytes, terms[spelling.term])
        }
    }

    mutating func count(_ text: String) -> Int {
        var total = 0
        LoomDocText.scanTokens(text) { bytes in
            let spelling = index(of: bytes)
            spellings[spelling].isInText = true
            let term = spellings[spelling].term
            touch(term)
            counts[term] += 1
            total += 1
        }
        return total
    }

    @discardableResult
    mutating func mark(_ text: String, field: UInt8) -> [Int] {
        var out: [Int] = []
        LoomDocText.scanTokens(text) { bytes in
            let term = spellings[index(of: bytes)].term
            touch(term)
            fields[term] |= field
            out.append(term)
        }
        return out
    }

    mutating func drain(_ body: (_ term: Int, _ count: Int32, _ field: UInt8) -> Void) {
        for term in touched {
            body(term, counts[term], fields[term])
            counts[term] = 0
            fields[term] = 0
        }
        touched.removeAll(keepingCapacity: true)
    }

    private mutating func touch(_ term: Int) {
        if counts[term] == 0, fields[term] == 0 { touched.append(term) }
    }

    private func slot(for bytes: [UInt8]) -> Int {
        var hash: UInt64 = 0xCBF2_9CE4_8422_2325
        for byte in bytes { hash = (hash ^ UInt64(byte)) &* 0x100_0000_01B3 }
        var slot = Int(truncatingIfNeeded: hash ^ hash >> 32) & (slots.count - 1)
        while slots[slot] >= 0, spellings[Int(slots[slot])].bytes != bytes { slot = (slot + 1) & (slots.count - 1) }
        return slot
    }

    private mutating func index(of bytes: [UInt8]) -> Int {
        let found = slot(for: bytes)
        if slots[found] >= 0 { return Int(slots[found]) }
        let stem = LoomDocText.stem(String(decoding: bytes, as: UTF8.self))
        let term = termIndex[stem] ?? terms.count
        if term == terms.count {
            termIndex[stem] = term
            terms.append(stem)
            counts.append(0)
            fields.append(0)
        }
        slots[found] = Int32(spellings.count)
        spellings.append((bytes, term, false))
        if spellings.count * 2 > slots.count {
            slots = [Int32](repeating: -1, count: slots.count * 2)
            for index in spellings.indices { slots[slot(for: spellings[index].bytes)] = Int32(index) }
        }
        return spellings.count - 1
    }
}

public final class LoomDocIndex {
    public struct Hit {
        public let section: LoomDocSection
        public let score: Double
        public let parts: [Double]
        public let matched: Set<String>
    }

    struct Posting {
        let section: Int32
        let weight: Float
    }

    public let sections: [LoomDocSection]
    let positions: [String: Int]
    let postings: [String: [Posting]]
    let inverse: [String: Double]
    let vocabulary: [String: [[UInt8]]]
    let surface: [String: [([UInt8], String)]]
    let heads: [[String]]
    let symbols: [Set<String>]

    public init(_ input: [LoomDocSection]) {
        var unique: [LoomDocSection] = []
        var positions: [String: Int] = [:]
        for section in input where positions[section.id] == nil {
            positions[section.id] = unique.count
            unique.append(section)
        }
        var words = Words()
        var entries: [(section: Int32, word: Int, count: Int32, field: UInt8)] = []
        var lengths: [Double] = []
        var heads: [[String]] = []
        var symbols: [Set<String>] = []
        for (index, section) in unique.enumerated() {
            let length = words.count(section.text)
            lengths.append(Double(max(8, length)))
            let names = words.mark(section.names + " " + section.id, field: 1)
            let title = words.mark(section.title, field: 2)
            words.mark(section.keywords, field: 4)
            heads.append(names.map { words.terms[$0] } + [""] + title.map { words.terms[$0] })
            words.drain { entries.append((Int32(index), $0, $1, $2)) }
            var exact = Set(LoomDocText.symbols(section.names))
            exact.insert(section.id.lowercased())
            if let leaf = section.id.split(separator: "/").last { exact.insert(leaf.lowercased()) }
            symbols.append(exact)
        }
        let average = lengths.reduce(0, +) / Double(max(1, lengths.count))
        var lists = [[Posting]](repeating: [], count: words.terms.count)
        for entry in entries {
            let norm = 1.2 * (0.25 + 0.75 * lengths[Int(entry.section)] / max(1, average))
            let tf = Double(entry.count)
            var weight = tf * 2.2 / (tf + norm)
            if entry.field & 1 != 0 { weight += 2.4 }
            if entry.field & 2 != 0 { weight += 1.6 }
            if entry.field & 4 != 0 { weight += 1.3 }
            lists[entry.word].append(Posting(section: entry.section, weight: Float(weight)))
        }
        let postings = Dictionary(uniqueKeysWithValues: zip(words.terms, lists))
        let total = Double(unique.count)
        var inverse: [String: Double] = [:]
        var vocabulary: [String: [[UInt8]]] = [:]
        for (term, list) in zip(words.terms, lists) {
            let count = Double(list.count)
            inverse[term] = log(1 + (total - count + 0.5) / (count + 0.5))
            if let first = term.first { vocabulary[String(first), default: []].append(Array(term.utf8)) }
        }
        self.sections = unique
        self.positions = positions
        self.postings = postings
        self.inverse = inverse
        var surface: [String: [([UInt8], String)]] = [:]
        for (raw, stem) in words.forms {
            if let first = String(decoding: raw, as: UTF8.self).first { surface[String(first), default: []].append((raw, stem)) }
        }
        self.vocabulary = vocabulary
        self.surface = surface
        self.heads = heads
        self.symbols = symbols
    }

    public func section(_ id: String) -> LoomDocSection? {
        if let position = positions[id] { return sections[position] }
        guard let match = positions.first(where: { $0.key.caseInsensitiveCompare(id) == .orderedSame }) else { return nil }
        return sections[match.value]
    }

    func expansions(_ term: String) -> [(String, Double)] {
        var out: [(String, Double)] = []
        if postings[term] != nil { out.append((term, 1)) }
        guard let first = term.first, let candidates = vocabulary[String(first)] else { return out }
        let bytes = Array(term.utf8)
        let typoLimit = bytes.count >= 8 ? 2 : 1
        var typos: [String] = []
        for candidate in candidates where candidate != bytes {
            if bytes.count >= 4, candidate.count > bytes.count, candidate.starts(with: bytes) {
                out.append((String(decoding: candidate, as: UTF8.self), candidate.count - bytes.count <= 3 ? 0.85 : 0.55))
            } else if candidate.count >= 4, bytes.count > candidate.count, bytes.count - candidate.count <= 3, bytes.starts(with: candidate) {
                out.append((String(decoding: candidate, as: UTF8.self), 0.7))
            } else if out.count < 3, bytes.count >= 5, abs(candidate.count - bytes.count) <= typoLimit,
                      LoomDocText.withinTypoLimit(bytes, candidate, limit: typoLimit) {
                typos.append(String(decoding: candidate, as: UTF8.self))
                typos.sort()
                if typos.count > 3 { typos.removeLast() }
            }
        }
        for typo in typos where out.count < 3 { out.append((typo, 0.6)) }
        if postings[term] == nil, bytes.count >= 5, let forms = surface[String(first)] {
            var seen = Set(out.map(\.0))
            for (raw, stem) in forms where abs(raw.count - bytes.count) <= typoLimit && !seen.contains(stem) {
                if LoomDocText.withinTypoLimit(bytes, raw, limit: typoLimit) {
                    out.append((stem, 0.6))
                    seen.insert(stem)
                }
            }
        }
        if out.count > 24 {
            out.sort { $0.1 == $1.1 ? $0.0 < $1.0 : $0.1 > $1.1 }
            out.removeLast(out.count - 24)
        }
        return out
    }

    static let inflections: Set<String> = ["", "s", "es", "ing", "ings", "ed", "er", "ers", "ion", "ions"]

    static func isInflection(_ word: String, of term: String) -> Bool {
        word.hasPrefix(term) && inflections.contains(String(word.dropFirst(term.count)))
    }

    public func rank(_ query: String, kinds: Set<String>? = nil, limit: Int = 10) -> [Hit] {
        let terms = LoomDocText.queryTerms(query)
        let wanted = Set(LoomDocText.symbols(query))
        let expandedTerms = terms.map { expansions($0.text) }
        let emptyRow = [Double](repeating: 0, count: terms.count)
        var parts: [Int: [Double]] = [:]
        for (termIndex, term) in terms.enumerated() {
            let exact = inverse[term.text]
            for (word, closeness) in expandedTerms[termIndex] {
                guard let list = postings[word] else { continue }
                let rarity = inverse[word] ?? 1
                let factor = closeness * term.weight * (Self.isInflection(word, of: term.text) ? rarity : min(rarity, exact ?? rarity))
                for posting in list {
                    let index = Int(posting.section)
                    if let kinds, !kinds.contains(sections[index].kind) { continue }
                    let value = factor * Double(posting.weight)
                    if value > parts[index, default: emptyRow][termIndex] {
                        parts[index, default: emptyRow][termIndex] = value
                    }
                }
            }
        }
        let phraseCount = max(1, terms.filter(\.phrase).count)
        var scores: [(index: Int, score: Double)] = []
        scores.reserveCapacity(parts.count)
        for (index, row) in parts {
            let sum = row.reduce(0, +)
            guard sum > 0 else { continue }
            var covered = 0
            for (termIndex, term) in terms.enumerated() where term.phrase && row[termIndex] > 0 { covered += 1 }
            var score = sum * (0.35 + 0.65 * Double(covered) / Double(phraseCount))
            score += phraseBonus(index, terms, row)
            if !wanted.isDisjoint(with: symbols[index]) { score = score * 1.6 + 4 }
            scores.append((index, score * sections[index].prior))
        }
        scores.sort { $0.score == $1.score ? sections[$0.index].id < sections[$1.index].id : $0.score > $1.score }
        let selected = scores.prefix(limit)
        guard !selected.isEmpty else { return [] }
        let selectedIndices = Set(selected.map { Int32($0.index) })
        let termsWithPostings = Set(expandedTerms.flatMap { $0.map(\.0) })
        var matched: [Int32: Set<String>] = [:]
        for word in termsWithPostings {
            guard let list = postings[word] else { continue }
            if selectedIndices.count < list.count / 8 {
                for index in selectedIndices where Self.containsPosting(list, section: index) {
                    matched[index, default: []].insert(word)
                }
            } else {
                for posting in list where selectedIndices.contains(posting.section) {
                    matched[posting.section, default: []].insert(word)
                }
            }
        }
        return selected.compactMap { candidate in
            guard let row = parts[candidate.index] else { return nil }
            return Hit(section: sections[candidate.index], score: candidate.score, parts: row, matched: matched[Int32(candidate.index)] ?? [])
        }
    }

    private static func containsPosting(_ list: [Posting], section: Int32) -> Bool {
        let index = list.prefixEnd { $0.section < section }
        return index < list.count && list[index].section == section
    }

    func phraseBonus(_ index: Int, _ terms: [LoomDocText.QueryTerm], _ row: [Double]) -> Double {
        let used = terms.indices.filter { terms[$0].phrase && row[$0] > 0 }
        guard used.count >= 2 else { return 0 }
        let head = heads[index]
        guard head.count >= 2 else { return 0 }
        var bonus = 0.0
        for (first, second) in zip(used, used.dropFirst()) {
            let a = terms[first].text
            let b = terms[second].text
            for (x, y) in zip(head, head.dropFirst()) where (x.hasPrefix(a) && y.hasPrefix(b)) || (x.hasPrefix(b) && y.hasPrefix(a)) {
                bonus += 0.5 * (row[first] + row[second])
                break
            }
        }
        return bonus
    }

    public static func size(_ bytes: Int) -> String {
        bytes < 1024 ? "\(bytes) B" : String(format: "%.1f KB", Double(bytes) / 1024)
    }

    public func search(_ query: String, kinds: Set<String>? = nil, budget: Int = 6000, maxHits: Int = 8, read: (String) -> String) -> String? {
        let hits = rank(query, kinds: kinds, limit: maxHits)
        guard let best = hits.first else { return nil }
        let strong = hits.filter { $0.score >= best.score * 0.2 }
        var lines = ["\(strong.count) section\(strong.count == 1 ? "" : "s") for \"\(query)\", best first. Read one with \(read("<id>")); a long one continues with part 2, 3, …", ""]
        for (offset, hit) in strong.enumerated() {
            let bytes = hit.section.text.utf8.count
            lines.append("\(offset + 1). \(hit.section.id) · \(hit.section.title) · \(Self.size(bytes))")
            let excerpt = LoomDocText.excerpt(hit.section.text, matching: hit.matched)
            if !excerpt.isEmpty { lines.append("   " + excerpt) }
        }
        var out = lines.joined(separator: "\n")
        var shown = 0
        for hit in strong.prefix(2) {
            let remaining = budget - out.utf8.count - 80
            let text = hit.section.text
            if text.utf8.count <= remaining {
                out += "\n\n--- \(hit.section.id)\n" + text
                shown += 1
            } else if shown == 0, remaining > 1200 {
                out += "\n\n--- \(hit.section.id) (first part)\n" + LoomDocIndex.clip(text, remaining) + "\n… continues: \(read(hit.section.id))"
                shown += 1
            }
        }
        return out
    }

    private static func lines(of text: String) -> [Substring] {
        text.split(omittingEmptySubsequences: false) { $0 == "\n" || $0 == "\r\n" }
    }

    public static func clip(_ text: String, _ limit: Int) -> String {
        guard text.utf8.count > limit else { return text }
        var used = 0
        var lines: [Substring] = []
        for line in Self.lines(of: text) {
            used += line.utf8.count + 1
            if used > limit { break }
            lines.append(line)
        }
        return lines.joined(separator: "\n")
    }

    private static func pagePrefix(_ line: Substring, bytes: Int) -> Substring {
        var remaining = bytes
        let prefix = line.prefix { character in
            remaining -= character.utf8.count
            return remaining >= 0
        }
        guard !prefix.isEmpty else { return line.prefix(1) }
        let piece = prefix.lastIndex(where: \.isWhitespace).map { prefix[...$0] } ?? prefix
        if line[piece.endIndex...].hasPrefix("```"), !piece.dropLast().isEmpty {
            return piece.dropLast()
        }
        return piece
    }

    public static func pages(_ text: String, limit: Int) -> [String] {
        guard limit > 0 else { return [""] }
        var pages: [String] = []
        var current: [Substring] = []
        var used = 0
        var fence = false
        var opener: Substring?
        let closingSize = "\n```".utf8.count
        func finishPage() {
            if opener != nil { current.append("```") }
            pages.append(current.joined(separator: "\n"))
            current = opener.map { [$0] } ?? []
            used = opener.map { $0.utf8.count + 1 } ?? 0
        }
        for line in Self.lines(of: text) {
            let marker = line.hasPrefix("```")
            let repeatOpener = marker && !fence && line.utf8.count <= limit / 2
                && line.utf8.count + 1 + closingSize < limit
            let needsClosing = marker ? repeatOpener : opener != nil
            var closingBytes = needsClosing ? closingSize : 0
            let hasContent = current.count > (opener == nil ? 0 : 1)
            if hasContent, used + line.utf8.count + closingBytes > limit {
                finishPage()
            }
            var rest = line
            while rest.utf8.count > limit - used - closingBytes {
                let available = limit - used - closingBytes
                let piece = pagePrefix(rest, bytes: available)
                if piece.utf8.count > available, opener != nil {
                    opener = nil
                    closingBytes = 0
                    finishPage()
                    continue
                }
                guard piece.endIndex < rest.endIndex else { break }
                current.append(piece)
                finishPage()
                rest = rest[piece.endIndex...]
            }
            current.append(rest)
            used += rest.utf8.count + 1
            if marker {
                fence.toggle()
                opener = repeatOpener ? line : nil
            }
        }
        if !current.isEmpty { pages.append(current.joined(separator: "\n")) }
        return pages.isEmpty ? [""] : pages
    }

    public func read(_ id: String, part: Int = 1, limit: Int = 8000, read: (String, Int) -> String) -> String? {
        guard let section = section(id) else { return nil }
        return Self.page(section.text, id: section.id, title: section.title, part: part, limit: limit, read: read)
    }

    public static func page(_ text: String, id: String, title: String, part: Int, limit: Int, read: (String, Int) -> String) -> String {
        let all = pages(text, limit: max(1000, limit - 300))
        let index = min(max(1, part), all.count)
        var header = "\(id) · \(title)"
        if all.count > 1 { header += " · part \(index) of \(all.count)" }
        var out = header + "\n\n" + all[index - 1]
        if index < all.count { out += "\n\n… next: \(read(id, index + 1))" }
        return out
    }

    public static func contents(_ markdown: String, title: String, part: Int, limit: Int, read: (Int) -> String) -> String {
        guard markdown.utf8.count > limit else { return markdown }
        var toc: [String] = []
        var fence = false
        for line in Self.lines(of: markdown) {
            if line.hasPrefix("```") { fence.toggle() }
            guard !fence, let level = LoomDocs.headingLevel(String(line)), level >= 2, level <= 3 else { continue }
            toc.append(String(repeating: "  ", count: level - 2) + "- " + line.dropFirst(level + 1))
        }
        var tocText = toc.joined(separator: "\n")
        if tocText.utf8.count > limit / 4 { tocText = clip(tocText, limit / 4) + "\n  …" }
        let all = pages(markdown, limit: max(1000, limit - tocText.utf8.count - 400))
        let index = min(max(1, part), all.count)
        var out = "\(title): part \(index) of \(all.count) (\(size(markdown.utf8.count)) in all)"
        if !tocText.isEmpty { out += "\n\nContents:\n" + tocText }
        out += "\n\n" + all[index - 1]
        if index < all.count { out += "\n\n… next part: \(read(index + 1))" }
        return out
    }
}
