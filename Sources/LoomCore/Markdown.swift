import Foundation

public struct LoomMarkdown {
    public var string: String
    public var bold: [NSRange]
    public var links: [(range: NSRange, target: String)]

    public static let linksOnly = "links"

    private static let star = UInt8(ascii: "*")
    private static let backslash = UInt8(ascii: "\\")

    public static func needsParsing(_ text: String, bold: Bool = true) -> Bool {
        guard mayHoldMarkers(text, rich: false, bold: bold) else { return false }
        var first: UInt8 = 0, second: UInt8 = 0
        var read = 0
        for byte in text.utf8 {
            read += 1
            if byte == UInt8(ascii: "[") { return true }
            guard bold, byte & 0xC0 != 0x80 else { continue }
            if byte == star, second == star, !mayPrepend(first), startsCluster(text.utf8.dropFirst(read)) { return true }
            first = second
            second = byte
        }
        return bold && text.contains("**")
    }

    private static func mayPrepend(_ lead: UInt8) -> Bool {
        switch lead {
        case 0xD8, 0xDB, 0xDC, 0xE0, 0xF0: return true
        default: return false
        }
    }

    private static func startsCluster(_ bytes: some Sequence<UInt8>) -> Bool {
        var next = bytes.makeIterator()
        guard let lead = next.next(), lead >= 0x80 else { return true }
        switch lead {
        case 0xC2...0xCB, 0xD0, 0xD1, 0xE4...0xE9: return true
        case 0xE2:
            guard let second = next.next(), let third = next.next() else { return false }
            return second == 0x80 ? (0x90...0xA7).contains(third) : (0x84...0xAF).contains(second)
        case 0xF0:
            guard let second = next.next(), let third = next.next() else { return false }
            return second == 0x9F && third != 0x8F
        default: return false
        }
    }

    static func mayHoldMarkers(_ text: String, rich: Bool, bold: Bool = true) -> Bool {
        var second: UInt8 = 0, first: UInt8 = 0
        for byte in text.utf8 {
            switch byte {
            case UInt8(ascii: "["): return true
            case UInt8(ascii: "*"): if rich || bold { return true }
            case UInt8(ascii: "`"), UInt8(ascii: "~"), UInt8(ascii: "|"), UInt8(ascii: "\\"): if rich { return true }
            case 0xAF: if rich, second == 0xE1, first == 0xBF { return true }
            default: break
            }
            second = first
            first = byte
        }
        return false
    }

    private static func boldMarkers(in bytes: [UInt8], literalStars: Set<Int>) -> [Int] {
        var markers: [Int] = []
        var i = 0
        while i + 1 < bytes.count {
            guard bytes[i] == star, bytes[i + 1] == star, isMarker(in: bytes, at: i) else { i += 1; continue }
            if !literalStars.isEmpty, let literal = (i...i + 1).last(where: literalStars.contains) {
                i = literal + 1
            } else {
                markers.append(i)
                i += 2
            }
        }
        return markers
    }

    private static func isMarker(in bytes: [UInt8], at i: Int) -> Bool {
        if startsCluster(bytes[(i + 2)...]) { return true }
        let nearby = String(decoding: bytes[i..<min(i + 6, bytes.count)], as: UTF8.self) as NSString
        return nearby.range(of: "**").location == 0
    }

    private static func utf16Count(_ bytes: ArraySlice<UInt8>) -> Int {
        var count = 0
        for byte in bytes where byte & 0xC0 != 0x80 { count += byte >= 0xF0 ? 2 : 1 }
        return count
    }

    public static func parse(_ text: String, bold detectBold: Bool = true) -> LoomMarkdown {
        guard needsParsing(text, bold: detectBold) else { return LoomMarkdown(string: text, bold: [], links: []) }
        var source = Array(text.utf8)
        var labels: [(range: Range<Int>, target: String)] = []
        var literalStars: Set<Int> = []
        let found = source.contains(UInt8(ascii: "[")) ? links(in: source) : []
        if !found.isEmpty {
            var opened: [UInt8] = []
            opened.reserveCapacity(source.count)
            var start = 0
            for link in found {
                opened.append(contentsOf: source[start..<link.open])
                let label = opened.count
                unescape(source[(link.open + 1)..<link.close], into: &opened) { literalStars.insert($0) }
                labels.append((label..<opened.count, unescape(String(decoding: source[link.target], as: UTF8.self))))
                start = link.end + 1
            }
            opened.append(contentsOf: source[start...])
            source = opened
        }
        let markers = detectBold ? boldMarkers(in: source, literalStars: literalStars) : []
        if labels.isEmpty, markers.isEmpty { return LoomMarkdown(string: text, bold: [], links: []) }
        var output: [UInt8] = []
        if !markers.isEmpty { output.reserveCapacity(source.count) }
        var bold: [NSRange] = []
        var cursor = 0
        var offset = 0
        for (index, marker) in markers.enumerated() {
            if cursor < marker {
                let length = utf16Count(source[cursor..<marker])
                output.append(contentsOf: source[cursor..<marker])
                if index % 2 == 1 {
                    if let last = bold.last, last.upperBound == offset {
                        bold[bold.count - 1].length += length
                    } else {
                        bold.append(NSRange(location: offset, length: length))
                    }
                }
                offset += length
            }
            cursor = marker + 2
        }
        if markers.isEmpty { output = source } else { output.append(contentsOf: source[cursor...]) }
        var links: [(range: NSRange, target: String)] = []
        var index = 0
        var read = 0
        var units = 0
        func position(_ boundary: Int) -> Int {
            while index < markers.count, markers[index] + 2 <= boundary { index += 1 }
            let partial = index < markers.count ? max(0, boundary - markers[index]) : 0
            let end = boundary - index * 2 - partial
            units += utf16Count(output[read..<end])
            read = end
            return units
        }
        for label in labels {
            let start = position(label.range.lowerBound)
            let end = position(label.range.upperBound)
            appendLink(label.target, range: NSRange(location: start, length: end - start), to: &links)
        }
        return LoomMarkdown(string: String(decoding: output, as: UTF8.self), bold: bold, links: links)
    }

    public static func forEachLinkRun(_ text: String, keepUnmatchedBrackets: Bool = true, _ append: (String, String?) -> Void) {
        guard text.utf8.contains(UInt8(ascii: "[")) else {
            if !text.isEmpty { append(text, nil) }
            return
        }
        let bytes = Array(text.utf8)
        func piece(_ range: Range<Int>) -> String {
            String(decoding: bytes[range], as: UTF8.self)
        }
        func plain(_ range: Range<Int>) {
            var start = range.lowerBound
            if !keepUnmatchedBrackets {
                for i in range where bytes[i] == UInt8(ascii: "[") {
                    if start < i { append(piece(start..<i), nil) }
                    start = i + 1
                }
            }
            if start < range.upperBound {
                append(start == 0 && range.upperBound == bytes.count ? text : piece(start..<range.upperBound), nil)
            }
        }
        var start = 0
        for link in links(in: bytes) {
            plain(start..<link.open)
            append(unescape(piece(link.open + 1 ..< link.close)), unescape(piece(link.target)))
            start = link.end + 1
        }
        plain(start..<bytes.count)
    }

    static func links<Unit: BinaryInteger>(in units: [Unit], code: [LoomMarkdownCode] = []) -> [LoomMarkdownLink] {
        var interior = [Bool](repeating: false, count: code.isEmpty ? 0 : units.count)
        for span in code {
            for position in span.open..<span.end { interior[position] = true }
        }
        func usable(_ i: Int) -> Bool {
            interior.isEmpty || !interior[i]
        }
        var links: [LoomMarkdownLink] = []
        var start = 0
        var opens: [Int] = []
        var targets = LinkTargets()
        for i in units.indices where i >= start {
            guard usable(i) else { continue }
            if units[i] == 91, !isEscaped(in: units, at: i) {
                opens.append(i)
                continue
            }
            guard units[i] == 93, !isEscaped(in: units, at: i), let open = opens.popLast() else { continue }
            guard i + 1 < units.count, units[i + 1] == 40 else { continue }
            if let (target, end) = targetWithTitle(in: units, from: i + 2), usable(end) {
                links.append(LoomMarkdownLink(open: open, close: i, target: target, end: end))
                start = end + 1
            } else {
                guard let first = (i + 2..<units.count).first(where: { usable($0) && units[$0] == 41 && !isEscaped(in: units, at: $0) }) else { break }
                let end = targets.end(in: units, open: i + 1, firstClose: first, usable: usable)
                links.append(LoomMarkdownLink(open: open, close: i, target: (i + 2)..<end, end: end))
                start = end + 1
            }
            opens.removeAll(keepingCapacity: true)
        }
        return links
    }

    package static func appendLink(_ target: String, range: NSRange, to links: inout [(range: NSRange, target: String)]) {
        guard range.length > 0 else { return }
        if let last = links.last, last.range.upperBound == range.location, LoomText.identical(last.target, target) {
            links[links.count - 1].range.length += range.length
        } else {
            links.append((range, target))
        }
    }

    static func isASCIIPunctuation(_ unit: UInt16) -> Bool {
        switch unit {
        case 33...47, 58...64, 91...96, 123...126: return true
        default: return false
        }
    }

    static func unescape(_ text: String) -> String {
        guard text.utf8.contains(backslash) else { return text }
        var result: [UInt8] = []
        result.reserveCapacity(text.utf8.count)
        unescape(text.utf8, into: &result) { _ in }
        return String(decoding: result, as: UTF8.self)
    }

    private static func unescape(_ bytes: some Sequence<UInt8>, into result: inout [UInt8], literalStar: (Int) -> Void) {
        var escaped = false
        for byte in bytes {
            if !escaped, byte == backslash {
                escaped = true
                continue
            }
            if escaped {
                escaped = false
                if !isASCIIPunctuation(UInt16(byte)) { result.append(backslash) }
                if byte == star { literalStar(result.count) }
            }
            result.append(byte)
        }
        if escaped { result.append(backslash) }
    }
}

struct LinkTargets {
    private var pairs: [Int: Int]?

    mutating func end<Unit: BinaryInteger>(in units: [Unit], open: Int, firstClose: Int, usable: (Int) -> Bool) -> Int {
        guard units[(open + 1)..<firstClose].contains(40) else { return firstClose }
        if pairs == nil { pairs = Self.pairs(in: units, usable: usable) }
        return pairs?[open] ?? firstClose
    }

    private static func pairs<Unit: BinaryInteger>(in units: [Unit], usable: (Int) -> Bool) -> [Int: Int] {
        var pairs: [Int: Int] = [:]
        var opens: [Int] = []
        for i in units.indices {
            guard usable(i) else { continue }
            switch units[i] {
            case 9, 10, 13, 32: opens.removeAll(keepingCapacity: true)
            case 40 where !LoomMarkdown.isEscaped(in: units, at: i): opens.append(i)
            case 41 where !LoomMarkdown.isEscaped(in: units, at: i):
                if let open = opens.popLast() { pairs[open] = i }
            default: break
            }
        }
        return pairs
    }
}

public final class LoomMarkdownTemplate {
    private let prefix = "LMMDVALUE" + UUID().uuidString.replacingOccurrences(of: "-", with: "")
    private var values: [(String, String)] = []
    private var remainingUnits = 400_000

    public init() {}

    public func insert(_ value: String) -> String {
        guard values.count < 256, remainingUnits > 0 else { return "" }
        let text = String(decoding: value.utf16.prefix(remainingUnits), as: UTF16.self)
        remainingUnits -= text.utf16.count
        let marker = prefix + "N\(values.count)END"
        values.append((marker, text))
        return marker
    }

    public func plainRuns(_ template: String, emphasizeLinks: Bool = false) -> Value {
        let parsed = LoomMarkdown.parse(template)
        let source = parsed.string as NSString
        var emphasis = parsed.bold
        if emphasizeLinks {
            emphasis.append(contentsOf: parsed.links.map(\.range))
            emphasis.sort { $0.location < $1.location }
        }
        var runs: [Value] = []
        var remaining = 400_000
        func append(_ range: NSRange, bold: Bool) {
            guard range.length > 0, remaining > 0 else { return }
            let text = NSMutableString(string: source.substring(with: range))
            substitute(in: text, limit: remaining) { text.replaceExactly(in: $0, with: $1) }
            let bounded = String(decoding: (text as String).utf16.prefix(remaining), as: UTF16.self)
            remaining -= bounded.utf16.count
            runs.append(.record(["text": .string(bounded), "bold": .bool(bold)]))
        }
        var cursor = 0
        for range in emphasis {
            if cursor < range.location {
                append(NSRange(location: cursor, length: range.location - cursor), bold: false)
                cursor = range.location
            }
            if cursor < range.upperBound {
                append(NSRange(location: cursor, length: range.upperBound - cursor), bold: true)
                cursor = range.upperBound
            }
        }
        append(NSRange(location: cursor, length: source.length - cursor), bold: false)
        return .list(runs)
    }

    public func substituted(_ text: String) -> String {
        let result = NSMutableString(string: text)
        substitute(in: result, limit: 400_000) { result.replaceExactly(in: $0, with: $1) }
        return result as String
    }

    private func substitute(in text: NSString, limit: Int, replace: (NSRange, String) -> Void) {
        for (marker, value) in values {
            var end = text.length
            while end > 0 {
                let range = text.range(of: marker, options: .backwards, range: NSRange(location: 0, length: end))
                guard range.location != NSNotFound else { break }
                let available = max(0, limit - text.length + range.length)
                replace(range, String(decoding: value.utf16.prefix(available), as: UTF16.self))
                end = range.location
            }
        }
    }
}
