import Foundation
import LoomCore

extension LoomSyntax {

    public static func diagnose(_ source: String, prelude: String?, libraries: LoomLibraries? = nil, trust: LoomTrust = .app) -> LoomDiagnostic? {
        do {
            _ = try LoomCompiler.compile(source, prelude: prelude, libraries: libraries, trust: trust)
            return nil
        } catch let e as CompileError {
            return LoomDiagnostic(message: e.message, line: e.line, column: e.column, range: range(source, line: e.line, column: e.column))
        } catch {
            return LoomDiagnostic(message: "\(error)", line: 0, column: 0, range: NSRange(location: 0, length: 0))
        }
    }

    private static let componentKeyword: [UInt8] = Array("component".utf8)
    private static let stateKeyword: [UInt8] = Array("state".utf8)
    private static let letKeyword: [UInt8] = Array("let".utf8)
    private static let varKeyword: [UInt8] = Array("var".utf8)

    public static func components(_ source: String) -> [LoomComponentInfo] {
        let utf8 = source.utf8, end = source.utf8.endIndex
        var result: [LoomComponentInfo] = []
        var i = utf8.startIndex
        lazy var hidden = commentAndStringRanges(source)
        while i < end {
            guard utf8[i] == 0x63, let afterKeyword = matchASCII(utf8, at: i, literal: componentKeyword) else {
                i = utf8.index(after: i)
                continue
            }
            let offset = i.utf16Offset(in: source)
            if hidden.contains(where: { $0.contains(offset) }) {
                i = afterKeyword
                continue
            }
            let nameStart = skipWhitespace(source, from: afterKeyword)
            guard nameStart > afterKeyword && nameStart < end && isASCIIWordStart(utf8[nameStart]) else {
                i = afterKeyword
                continue
            }
            let nameEnd = skipWordChars(source, from: utf8.index(after: nameStart))
            let name = String(source[nameStart ..< nameEnd])
            let afterNameSpaces = skipWhitespace(source, from: nameEnd)
            if afterNameSpaces < end && utf8[afterNameSpaces] == 0x28 {
                let paramStart = utf8.index(after: afterNameSpaces)
                var close = paramStart
                while close < end && utf8[close] != 0x29 {
                    close = utf8.index(after: close)
                }
                if close < end {
                    let params = parseComponentParameters(source, start: paramStart, end: close)
                    result.append(LoomComponentInfo(name: name, parameters: params))
                    i = utf8.index(after: close)
                    continue
                }
            }
            result.append(LoomComponentInfo(name: name, parameters: []))
            i = afterNameSpaces
        }
        return result
    }

    private static func commentAndStringRanges(_ source: String) -> [Range<Int>] {
        let (tokens, comments) = lexed(source)
        let strings = tokens.compactMap { token -> Range<Int>? in
            guard case .string = token.kind else { return nil }
            return token.loc.offset..<token.end
        }
        return strings + comments.map { $0.0..<$0.1 }
    }

    public static func stateSlots(_ source: String) -> [String] {
        let utf8 = source.utf8, end = source.utf8.endIndex
        var slots: [String] = []
        var i = utf8.startIndex
        while i < end {
            let kwStart = skipWhitespace(source, from: i)
            guard kwStart < end else { break }
            let afterKeyword: String.UTF8View.Index?
            switch utf8[kwStart] {
            case 0x73: afterKeyword = matchASCII(utf8, at: kwStart, literal: stateKeyword)
            case 0x6C: afterKeyword = matchASCII(utf8, at: kwStart, literal: letKeyword)
            case 0x76: afterKeyword = matchASCII(utf8, at: kwStart, literal: varKeyword)
            default: afterKeyword = nil
            }
            if let afterKeyword {
                let nameStart = skipWhitespace(source, from: afterKeyword)
                if nameStart > afterKeyword && nameStart < end && isASCIIWordStart(utf8[nameStart]) {
                    let nameEnd = skipWordChars(source, from: utf8.index(after: nameStart))
                    slots.append(String(source[nameStart ..< nameEnd]))
                    i = advanceToNextLineStart(source, from: nameEnd)
                    continue
                }
            }
            i = advanceToNextLineStart(source, from: kwStart)
        }
        return slots
    }

    private static func matchASCII(_ utf8: String.UTF8View, at index: String.UTF8View.Index, literal: [UInt8]) -> String.UTF8View.Index? {
        var i = index
        let end = utf8.endIndex
        for byte in literal {
            guard i < end, utf8[i] == byte else { return nil }
            i = utf8.index(after: i)
        }
        return i
    }

    private static func isASCIIWordStart(_ byte: UInt8) -> Bool {
        (byte >= 0x41 && byte <= 0x5A) || (byte >= 0x61 && byte <= 0x7A) || byte == 0x5F
    }

    private static func isASCIIWordChar(_ byte: UInt8) -> Bool {
        isASCIIWordStart(byte) || (byte >= 0x30 && byte <= 0x39)
    }

    private static func isUnicodeWordScalar(_ scalar: Unicode.Scalar) -> Bool {
        if scalar.properties.isAlphabetic { return true }
        switch scalar.properties.generalCategory {
        case .nonspacingMark, .spacingMark, .enclosingMark, .decimalNumber, .connectorPunctuation: return true
        default: return scalar.value == 0x200C || scalar.value == 0x200D
        }
    }

    private static func skipWhitespace(_ source: String, from index: String.UTF8View.Index) -> String.UTF8View.Index {
        skip(source, from: index, ascii: { $0 == 0x20 || ($0 >= 0x09 && $0 <= 0x0D) }, other: CharacterSet.whitespacesAndNewlines.contains)
    }

    private static func skipWordChars(_ source: String, from index: String.UTF8View.Index) -> String.UTF8View.Index {
        skip(source, from: index, ascii: isASCIIWordChar, other: isUnicodeWordScalar)
    }

    @inline(__always)
    private static func skip(_ source: String, from index: String.UTF8View.Index, ascii: (UInt8) -> Bool, other: (Unicode.Scalar) -> Bool) -> String.UTF8View.Index {
        let utf8 = source.utf8
        var i = index
        while i < utf8.endIndex {
            if utf8[i] < 0x80 {
                guard ascii(utf8[i]) else { break }
                i = utf8.index(after: i)
            } else {
                guard let scalar = i.samePosition(in: source.unicodeScalars), other(source.unicodeScalars[scalar]) else { break }
                i = source.unicodeScalars.index(after: scalar)
            }
        }
        return i
    }

    private static func advanceToNextLineStart(_ source: String, from index: String.UTF8View.Index) -> String.UTF8View.Index {
        let utf8 = source.utf8, end = source.utf8.endIndex
        var i = index
        while i < end {
            let b = utf8[i]
            if b == 0x0A || b == 0x0B || b == 0x0C { return utf8.index(after: i) }
            if b == 0x0D {
                let next = utf8.index(after: i)
                if next < end && utf8[next] == 0x0A { return utf8.index(after: next) }
                return next
            }
            if b >= 0x80, let scalarIndex = i.samePosition(in: source.unicodeScalars) {
                let scalar = source.unicodeScalars[scalarIndex]
                let next = source.unicodeScalars.index(after: scalarIndex)
                if scalar.value == 0x85 || scalar.value == 0x2028 || scalar.value == 0x2029 { return next }
                i = next
                continue
            }
            i = utf8.index(after: i)
        }
        return end
    }

    private static func parseComponentParameters(_ source: String, start: String.UTF8View.Index, end: String.UTF8View.Index) -> [String] {
        let utf8 = source.utf8
        var params: [String] = []
        var cursor = start
        while cursor < end {
            var comma = cursor
            while comma < end && utf8[comma] != 0x2C {
                comma = utf8.index(after: comma)
            }
            var tokenStart = cursor
            while tokenStart < comma && (utf8[tokenStart] == 0x3D || utf8[tokenStart] == 0x3A) {
                tokenStart = utf8.index(after: tokenStart)
            }
            var tokenEnd = tokenStart
            while tokenEnd < comma && utf8[tokenEnd] != 0x3D && utf8[tokenEnd] != 0x3A {
                tokenEnd = utf8.index(after: tokenEnd)
            }
            if tokenEnd > tokenStart {
                let trimmed = trimHorizontalWhitespace(source, start: tokenStart, end: tokenEnd)
                if !trimmed.isEmpty {
                    params.append(trimmed)
                }
            }
            if comma == end { break }
            cursor = utf8.index(after: comma)
        }
        return params
    }

    private static func trimHorizontalWhitespace(_ source: String, start: String.UTF8View.Index, end: String.UTF8View.Index) -> String {
        let utf8 = source.utf8
        var s = start
        while s < end && (utf8[s] == 0x20 || utf8[s] == 0x09) {
            s = utf8.index(after: s)
        }
        var e = end
        while e > s {
            let prev = utf8.index(before: e)
            let b = utf8[prev]
            if b == 0x20 || b == 0x09 {
                e = prev
            } else {
                break
            }
        }
        guard s < e else { return "" }
        if utf8[s] >= 0x80 || utf8[utf8.index(before: e)] >= 0x80 {
            return String(source[s ..< e]).trimmingCharacters(in: .whitespaces)
        }
        return String(source[s ..< e])
    }

}
