import Foundation

public enum LoomCounterText {
    public struct Segment: Equatable {
        public let text: String
        public let numeric: Bool
        fileprivate(set) var decimalSeparator: Bool

        public init(text: String, numeric: Bool) {
            self.text = text
            self.numeric = numeric
            decimalSeparator = !numeric && text == "\u{066B}"
        }

        fileprivate init(literal: String) {
            text = literal
            numeric = false
            decimalSeparator = false
        }
    }

    private static func decimal(_ ch: Character) -> Int? {
        if let byte = ch.asciiValue { return (48...57).contains(byte) ? Int(byte) - 48 : nil }
        guard ch.unicodeScalars.count == 1, ch.unicodeScalars.first?.properties.generalCategory == .decimalNumber else { return nil }
        return ch.wholeNumberValue
    }

    public static func segments(_ text: String, count: String) -> [Segment] {
        var out: [Segment] = []
        func appendCount(_ value: Substring) {
            let start = out.count
            var hasDigits = false
            for ch in value {
                let numeric = decimal(ch) != nil
                if numeric && !hasDigits {
                    hasDigits = true
                    let point = out.count - 1
                    if point >= start, out[point].text == "." || out[point].text == ",",
                       point == start || startsFraction(after: out[point - 1].text) {
                        out[point].decimalSeparator = true
                    }
                }
                out.append(Segment(text: String(ch), numeric: numeric))
            }
        }
        if !count.isEmpty, count == text {
            out.reserveCapacity(text.utf8.count)
            appendCount(text[...])
            return out
        }
        if !count.isEmpty, let r = LoomText.firstMatch(of: count, in: text) {
            out.append(Segment(literal: String(text[..<r.lowerBound])))
            appendCount(text[r])
            out.append(Segment(literal: String(text[r.upperBound...])))
        } else {
            out.append(Segment(literal: text))
        }
        return out.filter { !$0.text.isEmpty }
    }

    private static func startsFraction(after text: String) -> Bool {
        guard let ch = text.first else { return false }
        return ch.isWhitespace || ch.isCurrencySymbol || ch == "+" || ch == "-" || ch == "\u{2212}"
    }

    public static func numericValue(_ segments: [Segment]) -> Int {
        var magnitude: Int64 = 0
        var remaining = 18
        digits: for segment in segments where segment.numeric {
            for ch in segment.text {
                guard let digit = decimal(ch) else { return 0 }
                magnitude = magnitude * 10 + Int64(digit)
                remaining -= 1
                if remaining == 0 { break digits }
            }
        }
        guard let value = Int(exactly: magnitude) else { return 0 }
        let first = segments.firstIndex(where: \.numeric) ?? segments.endIndex
        var prefix = segments[..<first].map(\.text).joined()
        if segments[..<first].last?.decimalSeparator == true { prefix.removeLast() }
        let lead = Array(prefix.reversed())
        let symbol = lead.prefix { $0 != "-" && $0 != "\u{2212}" && isCurrencyPart($0) }.count
        guard symbol < lead.count, lead[symbol] == "-" || lead[symbol] == "\u{2212}" else { return value }
        if symbol > 0, lead[symbol - 1].isWhitespace { return value }
        if symbol + 1 < lead.count, lead[symbol + 1].isLetter || lead[symbol + 1].isNumber { return value }
        return -value
    }

    private static func isCurrencyPart(_ ch: Character) -> Bool {
        ch.isCurrencySymbol || ch.isLetter || ch.isWhitespace || ch == "." || ch == "%" || ch == "\u{066A}"
            || ch.unicodeScalars.allSatisfy { $0.properties.generalCategory == .format }
    }
}
