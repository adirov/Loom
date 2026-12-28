import CLoomBridge
import Foundation
import LoomBridge

extension LoomSyntax {
    public static func tokens(_ source: String) -> [LoomToken] { highlight(source, paged: false).pages.first?.tokens ?? [] }

    package static func tokenPages(_ source: String) -> (pages: [LoomTokenPage], isClosed: Bool) { highlight(source, paged: true) }

    private static func highlight(_ source: String, paged: Bool) -> (pages: [LoomTokenPage], isClosed: Bool) {
        let bytes = Array(source.utf8)
        guard let words = try? loom_compiler_highlight(paged ? 1 : 0, bytes, bytes.count).numbers(), let closed = words.first else { return ([], false) }
        var at = 1, pages = [LoomTokenPage]()
        while at < words.count {
            guard words.count - at >= 2 else { return ([], false) }
            let start = Int(words[at]), count = Int(words[at + 1])
            at += 2
            guard count <= (words.count - at) / 3 else { return ([], false) }
            var tokens = [LoomToken]()
            tokens.reserveCapacity(count)
            for _ in 0..<count {
                guard let kind = LoomToken.Kind(rawValue: words[at]) else { return ([], false) }
                tokens.append(LoomToken(kind: kind, range: NSRange(location: Int(words[at + 1]), length: Int(words[at + 2]))))
                at += 3
            }
            pages.append(LoomTokenPage(start: start, tokens: tokens))
        }
        return (pages, closed != 0)
    }
}

public enum LoomFormatter {
    public static func format(_ source: String, indent: String = "    ") -> String { format(source, indent: indent, trackingLine: 1).text }

    package static func format(_ source: String, indent: String = "    ", trackingLine: Int) -> (text: String, line: Int) {
        guard let length = UInt32(exactly: indent.utf8.count), let line = UInt64(exactly: trackingLine) else { return (source, trackingLine) }
        let bytes = [0, 8, 16, 24].map { UInt8(truncatingIfNeeded: length >> $0) } + indent.utf8 + source.utf8
        guard let reply = try? loom_compiler_format(line, bytes, bytes.count).bytes(), let newline = reply.firstIndex(of: 10),
              let moved = Int(String(decoding: reply[..<newline], as: UTF8.self)) else { return (source, trackingLine) }
        return (String(decoding: reply[(newline + 1)...], as: UTF8.self), moved)
    }
}
