import CLoomBridge
import LoomBridge
import Foundation

public struct LoomMarkdown {
    public var string: String
    public var bold: [NSRange]
    public var links: [(range: NSRange, target: String)]

    public static let linksOnly = "links"
    fileprivate static let search: UInt64 = {
        if ("**\u{1ACF}" as NSString).range(of: "**").location != 0 { return UInt64(LOOM_MARKDOWN_UNICODE_17) }
        if ("**\u{0CC7}" as NSString).range(of: "**").location == 0 { return UInt64(LOOM_MARKDOWN_UNICODE_15) }
        return 0
    }()

    private static let star = UInt8(ascii: "*")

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

    public static func parse(_ text: String, bold detectBold: Bool = true) -> LoomMarkdown {
        let count = text.utf8.count
        guard needsParsing(text, bold: detectBold), UInt32(exactly: count) != nil else {
            return LoomMarkdown(string: text, bold: [], links: [])
        }
        let options = search | (detectBold ? UInt64(LOOM_MARKDOWN_BOLD) : 0)
        var result = MarkdownResult(capacity: 12 + count * 3)
        guard loom_markdown_parse(options, text, count, &result.bytes, result.bytes.count) == LOOM_BRIDGE_DONE else {
            return LoomMarkdown(string: text, bold: [], links: [])
        }
        let string = result.string()
        let boldCount = result.number()
        var bold: [NSRange] = []
        bold.reserveCapacity(boldCount)
        for _ in 0..<boldCount { bold.append(result.range()) }
        let linkCount = result.number()
        var links: [(NSRange, String)] = []
        links.reserveCapacity(linkCount)
        for _ in 0..<linkCount { links.append((result.range(), result.string())) }
        return LoomMarkdown(string: string, bold: bold, links: links)
    }

    public static func forEachLinkRun(_ text: String, keepUnmatchedBrackets: Bool = true, _ append: (String, String?) -> Void) {
        let count = text.utf8.count
        guard text.utf8.contains(UInt8(ascii: "[")), UInt32(exactly: count) != nil else {
            if !text.isEmpty { append(text, nil) }
            return
        }
        var result = MarkdownResult(capacity: 6 + count * 3)
        guard loom_markdown_runs(keepUnmatchedBrackets ? 1 : 0, text, count, &result.bytes, result.bytes.count) == LOOM_BRIDGE_DONE else {
            append(text, nil)
            return
        }
        while true {
            let kind = result.byte()
            if kind == 0 { return }
            let piece = result.string()
            append(piece, kind == 2 ? result.string() : nil)
        }
    }

    package static func appendLink(_ target: String, range: NSRange, to links: inout [(range: NSRange, target: String)]) {
        guard range.length > 0 else { return }
        if let last = links.last, last.range.upperBound == range.location, LoomText.identical(last.target, target) {
            links[links.count - 1].range.length += range.length
        } else {
            links.append((range, target))
        }
    }
}

private struct MarkdownResult {
    var bytes: [UInt8]
    var position = 0

    init(capacity: Int) {
        bytes = [UInt8](repeating: 0, count: capacity)
    }

    init?(_ answer: LoomBridgeAnswer) {
        guard let data = try? answer.bytes() else { return nil }
        bytes = data
    }

    mutating func number() -> Int {
        let i = position
        position += 4
        return Int(UInt32(bytes[i]) | UInt32(bytes[i + 1]) << 8 | UInt32(bytes[i + 2]) << 16 | UInt32(bytes[i + 3]) << 24)
    }

    mutating func range() -> NSRange {
        NSRange(location: number(), length: number())
    }

    mutating func string() -> String {
        let count = number()
        let start = position
        position += count
        return String(decoding: bytes[start..<position], as: UTF8.self)
    }

    mutating func byte() -> UInt8 {
        defer { position += 1 }
        return bytes[position]
    }
}

public final class LoomMarkdownTemplate {
    private let template: LoomBridgeObject?

    public init() {
        let unique = UUID().uuidString.replacingOccurrences(of: "-", with: "")
        template = try? LoomBridgeObject(loom_markdown_template(LoomMarkdown.search, unique, unique.utf8.count))
    }

    public func insert(_ value: String) -> String {
        guard let template, let bytes = try? loom_markdown_insert(template.id, value, value.utf8.count).bytes() else { return "" }
        return String(decoding: bytes, as: UTF8.self)
    }

    public func plainRuns(_ template: String, emphasizeLinks: Bool = false) -> Value {
        guard let object = self.template,
              var result = MarkdownResult(loom_markdown_plain_runs(object.id, template, template.utf8.count, LoomMarkdown.needsParsing(template), emphasizeLinks)) else { return .list([]) }
        var runs: [Value] = []
        while result.position < result.bytes.count {
            runs.append(.record(["text": .string(result.string()), "bold": .bool(result.byte() != 0)]))
        }
        return .list(runs)
    }

    public func substituted(_ text: String) -> String {
        guard let template, let bytes = try? loom_markdown_substitute(template.id, text, text.utf8.count).bytes() else { return text }
        return String(decoding: bytes, as: UTF8.self)
    }
}
