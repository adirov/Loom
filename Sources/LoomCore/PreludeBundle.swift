import Foundation

public struct LoomPreludeBundle: Equatable {
    public struct Family: Equatable {
        public var name: String
        public var text: String

        public init(name: String, text: String) {
            self.name = name
            self.text = text
        }
    }

    public static let marker = "//@family "

    public var core: String
    public var families: [Family]

    public init(core: String, families: [Family]) {
        self.core = core
        self.families = families
    }

    public init?(_ text: String) {
        let bytes = Array(text.utf8)
        let marker = Array(Self.marker.utf8)
        var starts: [Int] = []
        var index = 0
        while index < bytes.count {
            if bytes.count - index >= marker.count, bytes[index..<(index + marker.count)].elementsEqual(marker) {
                starts.append(index)
            }
            index = (bytes[index...].firstIndex(of: 0x0A) ?? bytes.count) + 1
        }
        guard let first = starts.first else { return nil }
        core = String(decoding: bytes[0..<max(0, first - 1)], as: UTF8.self)
        families = []
        for (position, start) in starts.enumerated() {
            let end = position + 1 < starts.count ? starts[position + 1] - 1 : bytes.count
            let nameStart = start + marker.count
            var newline = nameStart
            while newline < end, bytes[newline] != 0x0A { newline += 1 }
            let name = String(decoding: bytes[nameStart..<newline], as: UTF8.self)
            let body = newline < end ? String(decoding: bytes[(newline + 1)..<end], as: UTF8.self) : ""
            families.append(Family(name: name, text: body))
        }
    }

    public var text: String {
        var out = core
        for family in families {
            out += "\n" + Self.marker + family.name + "\n" + family.text
        }
        return out
    }

    public func owners() -> [String: Int] {
        var owners: [String: Int] = [:]
        for (index, family) in families.enumerated() {
            for name in LoomPreludeNames.declared(in: family.text) { owners[name] = index }
        }
        return owners
    }

    public mutating func append(_ definition: String, toFamily index: Int?) {
        if let index, families.indices.contains(index) {
            families[index].text += "\n" + definition + "\n"
        } else {
            core += "\n" + definition + "\n"
        }
    }
}

public enum LoomPreludeNames {
    public static func declared(in text: String) -> [String] {
        let bytes = Array(text.utf8)
        var names: [String] = []
        var index = 0
        while index < bytes.count {
            if let name = declaredName(bytes, at: index) { names.append(name) }
            index = (bytes[index...].firstIndex(of: 0x0A) ?? bytes.count) + 1
        }
        return names
    }

    static func declaredName(_ bytes: [UInt8], at index: Int) -> String? {
        guard let keyword = keywordLength(bytes, at: index) else { return nil }
        var start = index + keyword
        while start < bytes.count, bytes[start] == 0x20 { start += 1 }
        var end = start
        while end < bytes.count, isIdentifierPart(bytes[end]) { end += 1 }
        guard end > start, isIdentifierStart(bytes[start]) else { return nil }
        return String(decoding: bytes[start..<end], as: UTF8.self)
    }

    public static func identifiers(in text: String) -> Set<String> { Set(words(in: text)) }

    package static func words(in text: String) -> [String] { LoomWordScan(text).words().map(\.text) }

    private static let keywords: [[UInt8]] = ["component ", "func ", "let ", "type ", "enum "].map { Array($0.utf8) }

    private static func keywordLength(_ bytes: [UInt8], at index: Int) -> Int? {
        for keyword in keywords where index + keyword.count <= bytes.count {
            if bytes[index..<(index + keyword.count)].elementsEqual(keyword) { return keyword.count }
        }
        return nil
    }

    private static func isIdentifierStart(_ byte: UInt8) -> Bool {
        (byte >= 0x41 && byte <= 0x5A) || (byte >= 0x61 && byte <= 0x7A) || byte == 0x5F
    }

    fileprivate static func isDigit(_ byte: UInt8) -> Bool {
        byte >= 0x30 && byte <= 0x39
    }

    fileprivate static func isIdentifierPart(_ byte: UInt8) -> Bool {
        isIdentifierStart(byte) || isDigit(byte)
    }
}

package struct LoomWord {
    package let text: String
    fileprivate let hash: UInt64
}

package struct LoomWordScan {
    private let bytes: [UInt8]
    private var found: [(range: Range<Int>, hash: UInt64)] = []

    package init(_ text: String) {
        bytes = Array(text.utf8)
        var recent = [Int](repeating: -1, count: min(4096, bytes.count / 8 + 1))
        var start = 0
        var hash: UInt64 = 0
        for index in 0...bytes.count {
            if index < bytes.count, LoomPreludeNames.isIdentifierPart(bytes[index]) {
                hash = LoomWordFilter.hash(hash, bytes[index])
                continue
            }
            if start < index, !LoomPreludeNames.isDigit(bytes[start]) {
                let slot = Int(hash % UInt64(recent.count))
                let known = recent[slot]
                if known < 0 || found[known].hash != hash || bytes[found[known].range] != bytes[start..<index] {
                    recent[slot] = found.count
                    found.append((start..<index, hash))
                }
            }
            start = index + 1
            hash = 0
        }
    }

    package func words(in filter: LoomWordFilter? = nil) -> [LoomWord] {
        found.compactMap { word in
            if let filter, !filter.mayContain(word.hash) { return nil }
            return LoomWord(text: String(decoding: bytes[word.range], as: UTF8.self), hash: word.hash)
        }
    }
}

package struct LoomWordFilter {
    private var bits = [UInt64](repeating: 0, count: 256)

    package init(_ words: some Sequence<String>) {
        for word in words {
            let bit = Self.bit(word.utf8.reduce(0, Self.hash))
            bits[bit >> 6] |= 1 << (bit & 63)
        }
    }

    package mutating func formUnion(_ other: LoomWordFilter) {
        for index in bits.indices { bits[index] |= other.bits[index] }
    }

    fileprivate static func hash(_ hash: UInt64, _ byte: UInt8) -> UInt64 { hash &* 31 &+ UInt64(byte) }

    private static func bit(_ hash: UInt64) -> Int { Int(truncatingIfNeeded: (hash &* 0x9E37_79B9_7F4A_7C15) >> 50) }

    fileprivate func mayContain(_ hash: UInt64) -> Bool {
        let bit = Self.bit(hash)
        return bits[bit >> 6] >> (bit & 63) & 1 != 0
    }
}

public struct LoomPreludeChanges {
    public let changed: Set<String>
    private let reaching: Set<String>

    public init(base: String, prelude: String) {
        let before = Self.definitions(in: base)
        let after = Self.definitions(in: prelude)
        var changed = Set<String>()
        for (name, body) in after where before[name] != body { changed.insert(name) }
        for name in before.keys where after[name] == nil { changed.insert(name) }
        self.changed = changed
        var callers: [String: [String]] = [:]
        for (name, body) in before {
            for word in LoomPreludeNames.identifiers(in: body) where word != name && before[word] != nil {
                callers[word, default: []].append(name)
            }
        }
        var reaching = changed
        var queue = Array(changed)
        while let next = queue.popLast() {
            for caller in callers[next] ?? [] where reaching.insert(caller).inserted {
                queue.append(caller)
            }
        }
        self.reaching = reaching
    }

    public var isEmpty: Bool { changed.isEmpty }

    public func affects(_ source: String) -> Bool {
        guard !reaching.isEmpty else { return false }
        return LoomPreludeNames.words(in: source).contains(where: reaching.contains)
    }

    package static func definitions(in text: String) -> [String: String] {
        let bytes = Array(text.utf8)
        let marker = Array(LoomPreludeBundle.marker.utf8)
        var definitions: [String: String] = [:]
        var name: String?
        var start = 0
        var contentEnd = 0
        func close() {
            guard let name else { return }
            definitions[name] = String(decoding: bytes[start..<contentEnd], as: UTF8.self)
        }
        var index = 0
        while index < bytes.count {
            let end = bytes[index...].firstIndex(of: 0x0A) ?? bytes.count
            if end - index >= marker.count, bytes[index..<(index + marker.count)].elementsEqual(marker) {
                close()
                name = nil
            } else if let declared = LoomPreludeNames.declaredName(bytes, at: index) {
                close()
                name = declared
                start = index
                contentEnd = end
            } else if name != nil, bytes[index..<end].contains(where: { $0 != 0x20 && $0 != 0x09 }) {
                contentEnd = end
            }
            index = end + 1
        }
        close()
        return definitions
    }
}
