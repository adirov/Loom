import Foundation
import LoomCore

extension LoomCoreTextBackend.Label {
    public struct SpanText {
        public private(set) var spans: [Span]
        public private(set) var length: Int

        public init(_ spans: [Span] = []) {
            self.spans = spans.filter { !$0.text.isEmpty }
            self.length = self.spans.reduce(0) { $0 + $1.text.utf16.count }
        }

        public init(_ text: String, font: LoomFont?, color: LoomColor?) {
            self.init([Span(text, font: font, color: color)])
        }

        init(markdownLinks text: String, substitute: (String) -> String, linkValue: (String) -> Any?, makeSpan: (String, Bool) -> Span) {
            var spans: [Span] = []
            LoomMarkdown.forEachLinkRun(text, keepUnmatchedBrackets: false) { run, target in
                var span = makeSpan(substitute(run), target != nil)
                span.linkValue = target.flatMap(linkValue)
                spans.append(span)
            }
            self.init(spans)
        }

        public var string: String { spans.map(\.text).joined() }

        public var label: LoomCoreTextBackend.Label { LoomCoreTextBackend.Label(spans: spans, color: nil) }

        @discardableResult
        public mutating func append(_ text: String, font: LoomFont?, color: LoomColor?) -> NSRange {
            let range = NSRange(location: length, length: text.utf16.count)
            append(SpanText(text, font: font, color: color))
            return range
        }

        public mutating func append(_ other: SpanText) {
            spans.append(contentsOf: other.spans)
            length += other.length
        }

        public mutating func update(_ range: NSRange, _ change: (inout Span) -> Void) {
            let lower = max(0, range.location)
            let upper = min(length, range.location + range.length)
            guard range.location != NSNotFound, lower < upper else { return }
            var result: [Span] = []
            result.reserveCapacity(spans.count + 2)
            var offset = 0
            for span in spans {
                let units = Array(span.text.utf16)
                let start = offset, end = offset + units.count
                offset = end
                guard start < upper, end > lower else {
                    result.append(span)
                    continue
                }
                let from = max(lower, start) - start, to = min(upper, end) - start
                func piece(_ a: Int, _ b: Int) -> Span {
                    span.replacingText(String(decoding: units[a ..< b], as: UTF16.self))
                }
                if from > 0 { result.append(piece(0, from)) }
                var changed = piece(from, to)
                change(&changed)
                result.append(changed)
                if to < units.count { result.append(piece(to, units.count)) }
            }
            spans = result
        }

        public mutating func updateAll(_ change: (inout Span) -> Void) {
            for index in spans.indices { change(&spans[index]) }
        }

        public func range(of text: String) -> NSRange {
            (string as NSString).range(of: text)
        }
    }
}
