import CLoomBridge
import LoomBridge
import Foundation

public enum LoomText {
    public static func fill(_ format: String, _ values: [String]) -> String? {
        var input = Array(format.utf8)
        for value in values { input.append(0xff); input.append(contentsOf: value.utf8) }
        return try? String(decoding: loom_page_fill(UInt64(values.count), input, input.count).bytes(), as: UTF8.self)
    }

    public static func isValidEmail(_ email: String) -> Bool {
        if let url = URL(string: email), url.host != nil || url.scheme != nil { return false }
        return email.range(of: #"\A[A-Z0-9a-z._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,64}\z"#, options: .regularExpression) != nil
    }

    package static func identical(_ a: String, _ b: String) -> Bool {
        guard a.utf8.count == b.utf8.count else { return false }
        if #available(macOS 26, *) { return identical(a.utf8.span, b.utf8.span) }
        return a.utf8.elementsEqual(b.utf8)
    }

    @available(macOS 26, *)
    static func identical(_ x: Span<UInt8>, _ y: Span<UInt8>) -> Bool {
        if x.isIdentical(to: y) { return true }
        guard x.count == y.count else { return false }
        for i in x.indices where x[i] != y[i] { return false }
        return true
    }

    static func firstMatch(of part: String, in text: String) -> Range<String.Index>? {
        #if os(Linux) || os(Android) || os(Windows)
        return text.firstRange(of: part)
        #else
        return text.range(of: part)
        #endif
    }
}

enum LoomLinkDetector {
    #if canImport(ObjectiveC)
    static let dataDetector = try? NSDataDetector(types: NSTextCheckingResult.CheckingType.link.rawValue)
    #endif
    static let tonRegex = try? NSRegularExpression(pattern: #"(?<![a-zA-Z0-9.-])(?>[a-zA-Z0-9.-]*?\b)([a-zA-Z0-9.-]+\.(?i:ton)\b)"#)
    static let tonConnectRegex = try? NSRegularExpression(pattern: #"\b(?i:tg|tc)://\?[^\s]*[^\s.,;:!?)\]"'>]"#)
    static let allowedSchemes: Set<String> = ["http", "https", "ftp", "tg", "mailto"]
    static let alphanumeric = CharacterSet.alphanumerics

    static func isAlphanumeric(_ units: [UInt16], at index: Int) -> Bool {
        switch units[index] {
        case 48 ... 57, 65 ... 90, 97 ... 122, 0xC0 ... 0xD6, 0xD8 ... 0xF6, 0xF8 ... 0x24F, 0x400 ... 0x481, 0x48A ... 0x52F: return true
        case 0 ..< 0x80: return false
        default: return alphanumeric.contains(scalar(units, at: index))
        }
    }

    static func scalar(_ units: [UInt16], at index: Int) -> UnicodeScalar {
        let unit = units[index]
        guard UTF16.isSurrogate(unit) else { return UnicodeScalar(unit) ?? "\u{FFFD}" }
        guard UTF16.isLeadSurrogate(unit), index + 1 < units.count, UTF16.isTrailSurrogate(units[index + 1]) else { return "\u{FFFD}" }
        return UTF16.decode(UTF16.EncodedScalar([unit, units[index + 1]]))
    }

    static func isMark(_ scalar: UnicodeScalar) -> Bool {
        switch scalar.properties.generalCategory {
        case .nonspacingMark, .spacingMark, .enclosingMark: return true
        default: return false
        }
    }

    static func mayHoldTonDomain(_ units: [UInt16]) -> Bool {
        guard units.count > 3 else { return false }
        for index in 0 ..< units.count - 3 where units[index] == 46 {
            if units[index + 1] | 32 == 116, units[index + 2] | 32 == 111, units[index + 3] | 32 == 110 { return true }
        }
        return false
    }

    static func mayHoldTonConnectLink(_ units: [UInt16]) -> Bool {
        guard units.count > 3 else { return false }
        for index in 0 ..< units.count - 3 where units[index] == 58 {
            if units[index + 1] == 47, units[index + 2] == 47, units[index + 3] == 63 { return true }
        }
        return false
    }

    static func mayHoldLink(_ bytes: [UInt8], mentions: Bool, hashtags: Bool, commands: Bool) -> Bool {
        var digitsInRow = 0
        var schemeSequence = 0
        var dotSequence = 0
        var lastChar: UInt8 = 0
        for c in bytes {
            if c > 64 {
                if lastChar == 46, dotSequence == 1 { return true }
                dotSequence = 0
                lastChar = c
                continue
            }
            if mentions && c == 64 { return true }
            if hashtags && c == 35 { return true }
            if c >= 48 && c <= 57 {
                digitsInRow += 1
                if digitsInRow >= 6 { return true }
                schemeSequence = 0
                dotSequence = 0
            } else if !(c != 32 && digitsInRow > 0) {
                digitsInRow = 0
            }
            if c == 58 {
                schemeSequence = 1
            } else if c == 47 {
                if commands || schemeSequence == 2 { return true }
                schemeSequence = schemeSequence == 1 ? 2 : 0
            } else if c == 46 {
                dotSequence = (dotSequence == 0 && lastChar != 32) ? 1 : 0
            } else if c != 32 && lastChar == 46 && dotSequence == 1 {
                return true
            } else {
                dotSequence = 0
            }
            lastChar = c
        }
        return false
    }

    static func rawRanges(in text: String, _ utf16: [UInt16], mentions: Bool, hashtags: Bool, commands: Bool, dotInMention: Bool) -> [NSRange] {
        let length = utf16.count
        var results: [NSRange] = []
        let full = NSRange(location: 0, length: length)
        #if canImport(ObjectiveC)
        dataDetector?.enumerateMatches(in: text, options: [], range: full) { match, _, _ in
            guard let match else { return }
            let scheme = match.url?.scheme?.lowercased()
            if (match.resultType == .link || match.resultType == .phoneNumber),
               scheme == nil || allowedSchemes.contains(scheme!) {
                results.append(match.range)
            }
        }
        #else
        results.append(contentsOf: LoomLinkScanner.ranges(in: utf16))
        #endif
        let connectRanges = mayHoldTonConnectLink(utf16) ? tonConnectRegex?.matches(in: text, options: [], range: full).map(\.range) ?? [] : []
        var connectCoverage = IndexSet()
        if !connectRanges.isEmpty {
            let detectedCoverage = results.reduce(into: IndexSet()) { coverage, range in
                coverage.insert(integersIn: range.location ..< range.upperBound)
            }
            for range in connectRanges {
                let span = range.location ..< range.upperBound
                if !detectedCoverage.intersects(integersIn: span), LoomLinkScanner.hasCompleteLinkTail(utf16, in: span) {
                    connectCoverage.insert(integersIn: span)
                }
            }
        }
        if mayHoldTonDomain(utf16) {
            tonRegex?.enumerateMatches(in: text, options: [], range: full) { match, _, _ in
                if let range = match?.range(at: 1), !connectCoverage.contains(integersIn: range.location ..< range.upperBound) {
                    results.append(range)
                }
            }
        }
        results.append(contentsOf: connectRanges)
        if mentions || hashtags || commands {
            var mentionStart = -1
            var hashtagStart = -1
            var commandStart = -1
            var previous: UInt16 = 0
            var i = 0
            while i < length {
                let c = utf16[i]
                if (mentions || hashtags) && commandStart == -1 {
                    if mentionStart != -1 {
                        let ok = (c >= 48 && c <= 57) || (c >= 97 && c <= 122) || (c >= 65 && c <= 90) || c == 95 || (dotInMention && c == 46)
                        if !ok {
                            if i > mentionStart + 1 {
                                let startChar = utf16[mentionStart + 1]
                                if i - mentionStart > 1 && !(startChar >= 48 && startChar <= 57) {
                                    results.append(NSRange(location: mentionStart, length: i - mentionStart))
                                }
                            }
                            mentionStart = -1
                        }
                    } else if hashtagStart != -1 {
                        if c != 95, !isAlphanumeric(utf16, at: i) || i == hashtagStart + 1 && isMark(scalar(utf16, at: i)) {
                            if i > hashtagStart + 1 {
                                results.append(NSRange(location: hashtagStart, length: i - hashtagStart))
                            }
                            hashtagStart = -1
                        }
                    }
                    if mentions && c == 64 { mentionStart = i }
                    else if hashtags && c == 35 { hashtagStart = i }
                }
                if commands && mentionStart == -1 && hashtagStart == -1 {
                    if commandStart != -1 && c != 64 && c != 95 && !isAlphanumeric(utf16, at: i) {
                        if i - commandStart > 1 {
                            results.append(NSRange(location: commandStart, length: i - commandStart))
                        }
                        commandStart = -1
                    } else if c == 47 && (previous == 0 || previous == 32 || previous == 10 || previous == 9) {
                        commandStart = i
                    }
                }
                previous = c
                i += UTF16.isLeadSurrogate(c) && i + 1 < length ? 2 : 1
            }
            if mentionStart != -1 && mentionStart + 1 < length {
                let startChar = utf16[mentionStart + 1]
                if length - mentionStart > 1 && !(startChar >= 48 && startChar <= 57) {
                    results.append(NSRange(location: mentionStart, length: length - mentionStart))
                }
            }
            if hashtagStart != -1 && hashtagStart + 1 < length {
                results.append(NSRange(location: hashtagStart, length: length - hashtagStart))
            }
            if commandStart != -1 && commandStart + 1 < length {
                results.append(NSRange(location: commandStart, length: length - commandStart))
            }
        }
        return results
    }
}

public func detectedTextLinks(in text: String, mentions: Bool = false, hashtags: Bool = false, commands: Bool = false, dotInMention: Bool = false) -> [(text: String, range: NSRange)] {
    let bytes = Array(text.utf8)
    guard LoomLinkDetector.mayHoldLink(bytes, mentions: mentions, hashtags: hashtags, commands: commands) else { return [] }
    let units = bytes.allSatisfy { $0 < 0x80 } ? bytes.map(UInt16.init) : Array(text.utf16)
    let raw = LoomLinkDetector.rawRanges(in: text, units, mentions: mentions, hashtags: hashtags, commands: commands, dotInMention: dotInMention)
    guard !raw.isEmpty else { return [] }
    let view = text.utf16
    var place = (offset: 0, index: view.startIndex)
    var isTaken = [Bool](repeating: false, count: units.count)
    return raw.compactMap { range in
        guard range.location >= 0, range.length >= 0,
              range.location <= units.count, range.length <= units.count - range.location else { return nil }
        let span = range.location ..< range.upperBound
        for index in span where isTaken[index] { return nil }
        for index in span { isTaken[index] = true }
        let start = view.index(place.index, offsetBy: span.lowerBound - place.offset)
        place = (span.upperBound, view.index(start, offsetBy: span.count))
        return (String(text[start ..< place.index]), range)
    }
}

public func textLinkRuns(in text: String) -> [(text: String, linked: Bool)] {
    let source = text as NSString
    var runs: [(String, Bool)] = []
    var start = 0
    for link in detectedTextLinks(in: text).sorted(by: { $0.range.location < $1.range.location }) where link.range.length > 0 {
        if start < link.range.location {
            runs.append((source.substring(with: NSRange(location: start, length: link.range.location - start)), false))
        }
        runs.append((link.text, true))
        start = NSMaxRange(link.range)
    }
    if start < source.length {
        runs.append((source.substring(from: start), false))
    }
    return runs
}

public struct LoomTextEdits {
    public var text: String { String(utf16Units: units[...]) }
    public let ranges: [NSRange?]
    fileprivate let units: [UInt16]

    public init?(_ text: String, marks: [(range: NSRange, replacement: String?)]) {
        guard text.utf8.count <= VM.stringLimit, marks.count <= VM.collectionLimit else { return nil }
        var replacements: [UInt8] = []
        let input = marks.map { mark -> LoomTextEditMark in
            guard let replacement = mark.replacement else {
                return LoomTextEditMark(offset: Int64(mark.range.location), length: Int64(mark.range.length), replacement_start: 1, replacement_end: 0)
            }
            let start = replacements.count
            replacements.append(contentsOf: replacement.utf8)
            return LoomTextEditMark(offset: Int64(mark.range.location), length: Int64(mark.range.length), replacement_start: start, replacement_end: replacements.count)
        }
        let answer = loom_text_edits(text, text.utf8.count, input, input.count, replacements, replacements.count)
        guard let result = try? answer.numbers(), let count = result.first,
              result.count == 1 + Int(count) + 2 * marks.count else { return nil }
        units = result[1..<(1 + Int(count))].map(UInt16.init)
        ranges = stride(from: 1 + Int(count), to: result.count, by: 2).map { i in
            let start = result[i], end = result[i + 1]
            return start == UInt32.max ? nil : NSRange(location: Int(start), length: Int(end - start))
        }
    }
}
