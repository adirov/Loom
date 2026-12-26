import LoomCore

public struct CompileError: Error, CustomStringConvertible {
    public let message: String
    public let line: Int
    public let column: Int
    public var file: String? = nil
    public var strict = false
    public var fix: LoomSourceFix? = nil
    var isLocated = false
    package internal(set) var isViewlessModule = false
    public var description: String { "\(line):\(column): \(message)" }
}

package struct Location { package var line: Int; var column: Int; package var offset: Int = 0 }

package enum TokenKind: Equatable {
    case ident(String)
    case number(Double, isInt: Bool)
    case string(String)
    case symbol(String)
    case eof
}

package struct Token {
    package var kind: TokenKind
    package var loc: Location
    package var end: Int = 0
    var contentLine: Int = 0
    package var interpolations: [Location] = []
    var integerMagnitude: UInt? = nil
}

package struct Lexer {
    struct RestartPoint {
        let offset: Int
        let line: Int
        let tokenIndex: Int
    }

    private struct Characters: RandomAccessCollection {
        private static let table = (UInt8(0)...127).map { Character(Unicode.Scalar($0)) }
        private static let rareCode = UInt8.max
        private(set) var codes: [UInt8]
        private let plain = Self.table
        private var others: [Character] = []
        private var pieces: [UInt32] = []
        private var rare: [Int: Character] = [:]
        private var returnCode: UInt8?
        let startIndex = 0
        var endIndex: Int { codes.count }

        init(_ source: some StringProtocol) {
            codes = Array(source.utf8)
            if !Self.isPlain(codes) { compact(source) }
        }

        private static func isPlain(_ codes: [UInt8]) -> Bool {
            var high: UInt8 = 0, returns: UInt8 = 0
            for code in codes {
                high |= code
                returns |= code == UInt8(ascii: "\r") ? 1 : 0
            }
            return high < 128 && returns == 0
        }

        private mutating func compact(_ source: some StringProtocol) {
            let bytes = codes
            var known = KnownScalars()
            var result: [UInt8] = []
            result.reserveCapacity(bytes.count)
            var input = Self.nextSpecial(in: bytes, from: 0), copied = 0
            var boundary = source.startIndex
            var boundaryOffset = 0
            while input < bytes.count {
                let byte = bytes[input]
                let scalar = byte < 128 ? (value: UInt32(byte), length: 1) : Self.scalar(in: bytes, at: input)
                let alone = Self.standsAlone(scalar.value)
                if byte >= 128, !alone, input > copied { input -= 1 }
                if input > copied { result.append(contentsOf: bytes[copied..<input]) }
                if alone, Self.endsCharacter(in: bytes, at: input + scalar.length) {
                    result.append(code(for: scalar.value, at: result.count, &known))
                    input += scalar.length
                } else {
                    boundary = source.utf8.index(boundary, offsetBy: input - boundaryOffset)
                    boundaryOffset = input
                    let character = source[boundary]
                    input += character.utf8.count
                    if input == boundaryOffset + 1 {
                        result.append(bytes[boundaryOffset])
                    } else if let pieces = Self.delimiterPieces(character) {
                        for piece in pieces { result.append(piece.asciiValue ?? code(for: piece, at: result.count, &known)) }
                    } else {
                        result.append(code(for: character, at: result.count, &known))
                    }
                }
                copied = input
                input = Self.nextSpecial(in: bytes, from: input)
            }
            result.append(contentsOf: bytes[copied...])
            codes = result
        }

        private static func nextSpecial(in bytes: [UInt8], from start: Int) -> Int {
            var index = start
            while index < bytes.count, bytes[index] < 128, bytes[index] != UInt8(ascii: "\r") { index += 1 }
            return index
        }

        private static func scalar(in bytes: [UInt8], at index: Int) -> (value: UInt32, length: Int) {
            let lead = UInt32(bytes[index])
            func next(_ offset: Int) -> UInt32 { UInt32(bytes[index + offset]) & 0x3F }
            if lead < 0xE0 { return ((lead & 0x1F) << 6 | next(1), 2) }
            if lead < 0xF0 { return ((lead & 0x0F) << 12 | next(1) << 6 | next(2), 3) }
            return ((lead & 0x07) << 18 | next(1) << 12 | next(2) << 6 | next(3), 4)
        }

        private static func standsAlone(_ scalar: UInt32) -> Bool {
            switch scalar {
            case 0xA1...0xAC, 0xAE...0x2FF, 0x370...0x482, 0x48A...0x52F, 0x2010...0x2027, 0x2030...0x205E, 0x20A0...0x20C0,
                 0x2190...0x2BFF, 0x3000...0x3029, 0x3041...0x3096, 0x309B...0x30FF, 0x3400...0x4DBF, 0x4E00...0x9FFF, 0xAC00...0xD7A3,
                 0xFF01...0xFF60: return true
            default: return false
            }
        }

        private static func endsCharacter(in bytes: [UInt8], at index: Int) -> Bool {
            index == bytes.count || bytes[index] < 128 || standsAlone(scalar(in: bytes, at: index).value)
        }

        private struct KnownScalars {
            var keys = [UInt32](repeating: 0, count: 256)
            var codes = [UInt8](repeating: 0, count: 256)

            func slot(for key: UInt32) -> Int {
                var slot = Int(key & 255)
                while keys[slot] != 0, keys[slot] != key { slot = (slot + 1) & 255 }
                return slot
            }
        }

        private mutating func code(for scalar: UInt32, at index: Int, _ known: inout KnownScalars) -> UInt8 {
            let slot = known.slot(for: scalar)
            if known.keys[slot] == scalar { return known.codes[slot] }
            return code(for: Unicode.Scalar(scalar).map { Character($0) } ?? "\u{FFFD}", at: index, &known)
        }

        private mutating func code(for character: Character, at index: Int, _ known: inout KnownScalars) -> UInt8 {
            let scalars = character.unicodeScalars
            let isReturn = character == "\r\n"
            let key = isReturn ? UInt32.max : scalars.count == 1 ? scalars.first?.value : nil
            guard let key else { return rareCode(for: character, at: index) }
            let slot = known.slot(for: key)
            if known.keys[slot] == key { return known.codes[slot] }
            guard others.count < Int(Self.rareCode) - 128 else { return rareCode(for: character, at: index) }
            let code = UInt8(128 + others.count)
            others.append(character)
            pieces.append(character.utf8.reversed().reduce(0) { $0 << 8 | UInt32($1) })
            if isReturn { returnCode = code }
            known.keys[slot] = key
            known.codes[slot] = code
            return code
        }

        private mutating func rareCode(for character: Character, at index: Int) -> UInt8 {
            rare[index] = character
            return Self.rareCode
        }

        static func delimiterPieces(_ character: Character) -> [Character]? {
            let scalars = character.unicodeScalars
            guard scalars.count > 1, let first = scalars.first, first == "\"" || first == ")" else { return nil }
            return [Character(first)] + Array(String(String.UnicodeScalarView(scalars.dropFirst())))
        }

        func byte(at index: Int) -> UInt8? {
            let code = codes[index]
            return code < 128 ? code : nil
        }

        func isNewline(at index: Int) -> Bool {
            let code = codes[index]
            if code < 128 { return code == UInt8(ascii: "\n") }
            return code == returnCode || code == Self.rareCode && rare[index] == "\r\n"
        }

        func utf16Count(at index: Int) -> Int {
            let code = codes[index]
            if code < 128 { return 1 }
            if code == Self.rareCode { return self[index].utf16.count }
            return code == returnCode || pieces[Int(code) - 128] > 0xFFFFFF ? 2 : 1
        }

        func text(_ range: Range<Int>) -> String {
            let part = codes[range]
            if others.isEmpty && rare.isEmpty || part.allSatisfy({ $0 < 128 }) { return String(decoding: part, as: UTF8.self) }
            var bytes: [UInt8] = []
            bytes.reserveCapacity(part.count * 3)
            for index in range {
                let code = codes[index]
                if code < 128 {
                    bytes.append(code)
                } else if code == Self.rareCode {
                    bytes.append(contentsOf: self[index].utf8)
                } else {
                    var piece = pieces[Int(code) - 128]
                    while piece != 0 {
                        bytes.append(UInt8(truncatingIfNeeded: piece))
                        piece >>= 8
                    }
                }
            }
            return String(decoding: bytes, as: UTF8.self)
        }

        subscript(index: Int) -> Character {
            let code = codes[index]
            if code < 128 { return plain[Int(code)] }
            return code < Self.rareCode ? others[Int(code) - 128] : rare[index] ?? "\u{FFFD}"
        }
    }

    static func columnCharacters(_ character: Character) -> [Character] {
        Characters.delimiterPieces(character) ?? [character]
    }

    private let chars: Characters
    var i = 0
    var line = 1
    var col = 1
    var u16 = 0
    var comments: [(Int, Int)] = []
    package var produced: [Token] = []
    var warnings: [CompileError] = []
    private(set) var spanningStrings: [Location] = []
    private(set) var unclosedComment: Location?
    private(set) var restartPoints: [RestartPoint]?
    private var lastRestartOffset: Int?
    private let skipsInvalidCharacters: Bool

    package init(_ source: some StringProtocol, offsetBase: Int = 0, line: Int = 1, recordRestartPoints: Bool = false, skipsInvalidCharacters: Bool = false) {
        chars = Characters(source)
        u16 = offsetBase
        self.line = line
        self.skipsInvalidCharacters = skipsInvalidCharacters
        restartPoints = recordRestartPoints ? [] : nil
        lastRestartOffset = offsetBase > 0 ? offsetBase : nil
    }

    private func symbol(_ byte: UInt8) -> String? {
        func follows(_ expected: Unicode.Scalar, at offset: Int = 1) -> Bool {
            i + offset < chars.codes.count && chars.codes[i + offset] == UInt8(ascii: expected)
        }
        switch byte {
        case UInt8(ascii: "{"): return "{"
        case UInt8(ascii: "}"): return "}"
        case UInt8(ascii: "("): return "("
        case UInt8(ascii: ")"): return ")"
        case UInt8(ascii: "["): return "["
        case UInt8(ascii: "]"): return "]"
        case UInt8(ascii: ","): return ","
        case UInt8(ascii: ":"): return ":"
        case UInt8(ascii: "/"): return "/"
        case UInt8(ascii: "%"): return "%"
        case UInt8(ascii: "$"): return "$"
        case UInt8(ascii: "."): return follows(".") && follows(".", at: 2) ? "..." : "."
        case UInt8(ascii: "&"): return follows("&") ? "&&" : nil
        case UInt8(ascii: "|"): return follows("|") ? "||" : nil
        case UInt8(ascii: "="):
            if follows(">") { return "=>" }
            return follows("=") ? "==" : "="
        case UInt8(ascii: "!"): return follows("=") ? "!=" : "!"
        case UInt8(ascii: "<"): return follows("=") ? "<=" : "<"
        case UInt8(ascii: ">"): return follows("=") ? ">=" : ">"
        case UInt8(ascii: "+"): return follows("=") ? "+=" : "+"
        case UInt8(ascii: "-"):
            if follows(">") { return "->" }
            return follows("=") ? "-=" : "-"
        case UInt8(ascii: "*"): return follows("=") ? "*=" : "*"
        case UInt8(ascii: "?"):
            if follows(".") { return "?." }
            return follows("?") ? "??" : "?"
        default: return nil
        }
    }

    func isPercentEnd(_ from: Int) -> Bool {
        var j = from
        while j < chars.count {
            switch chars[j] {
            case ")", ",", "]", "}", ":", ";", "\n", "\r\n":
                return true
            case let c where c.isWhitespace:
                j += 1
            case "/" where j + 1 < chars.count:
                if chars[j + 1] == "/" { return true }
                guard chars[j + 1] == "*" else { return false }
                j += 2
                while j + 1 < chars.count, chars[j] != "*" || chars[j + 1] != "/" { j += 1 }
                guard j + 1 < chars.count else { return false }
                j += 2
            default:
                return false
            }
        }
        return true
    }

    mutating func advance(allowRestart: Bool = false) {
        let newline: Bool
        if chars.codes[i] < 128 {
            u16 += 1
            newline = chars.codes[i] == UInt8(ascii: "\n")
        } else {
            u16 += chars.utf16Count(at: i)
            newline = chars.isNewline(at: i)
        }
        if newline {
            line += 1
            col = 1
            if allowRestart, restartPoints != nil, lastRestartOffset.map({ u16 - $0 >= 256 }) != false {
                restartPoints?.append(RestartPoint(offset: u16, line: line, tokenIndex: produced.count))
                lastRestartOffset = u16
            }
        } else {
            col += 1
        }
        i += 1
    }

    private static func isDigit(_ byte: UInt8) -> Bool {
        (UInt8(ascii: "0")...UInt8(ascii: "9")).contains(byte)
    }

    private func isNumber(at index: Int) -> Bool {
        chars.byte(at: index).map(Lexer.isDigit) ?? chars[index].isNumber
    }

    private static func isIdentifierStart(_ byte: UInt8) -> Bool {
        switch byte {
        case UInt8(ascii: "@")...UInt8(ascii: "Z"), UInt8(ascii: "_"), UInt8(ascii: "a")...UInt8(ascii: "z"): return true
        default: return false
        }
    }

    static func isIdentifierPart(_ character: Character) -> Bool {
        guard let byte = character.asciiValue else { return character.isLetter || character.isNumber }
        return isIdentifierPart(byte)
    }

    private static func isIdentifierPart(_ byte: UInt8) -> Bool {
        switch byte {
        case UInt8(ascii: "0")...UInt8(ascii: "9"), UInt8(ascii: "@")...UInt8(ascii: "Z"), UInt8(ascii: "_"), UInt8(ascii: "a")...UInt8(ascii: "z"): return true
        default: return false
        }
    }

    private enum InterpolationRegion {
        case expression(Int)
        case quotedString
        case rawString
        case lineComment
        case blockComment
    }

    private var atRawQuote: Bool {
        let quote = UInt8(ascii: "\"")
        return i + 2 < chars.codes.count && chars.codes[i] == quote && chars.codes[i + 1] == quote && chars.codes[i + 2] == quote
    }

    private mutating func scanInterpolation() -> Bool {
        var regions: [InterpolationRegion] = [.expression(1)]
        while i < chars.codes.count, let region = regions.last {
            let code = chars.codes[i]
            let next = i + 1 < chars.codes.count ? chars.codes[i + 1] : nil
            switch region {
            case let .expression(depth):
                switch code {
                case UInt8(ascii: "("): regions[regions.count - 1] = .expression(depth + 1)
                case UInt8(ascii: ")") where depth > 1: regions[regions.count - 1] = .expression(depth - 1)
                case UInt8(ascii: ")"):
                    regions.removeLast()
                    if regions.isEmpty { return true }
                case UInt8(ascii: "\"") where atRawQuote:
                    regions.append(.rawString)
                    advance(); advance()
                case UInt8(ascii: "\""): regions.append(.quotedString)
                case UInt8(ascii: "/") where next == UInt8(ascii: "/"):
                    regions.append(.lineComment)
                    advance()
                case UInt8(ascii: "/") where next == UInt8(ascii: "*"):
                    regions.append(.blockComment)
                    advance()
                default: break
                }
            case .quotedString:
                if code == UInt8(ascii: "\\"), let next {
                    if next == UInt8(ascii: "(") { regions.append(.expression(1)) }
                    advance()
                } else if code == UInt8(ascii: "\"") {
                    regions.removeLast()
                }
            case .rawString:
                if atRawQuote {
                    regions.removeLast()
                    advance(); advance()
                }
            case .lineComment:
                if chars.isNewline(at: i) { regions.removeLast() }
            case .blockComment:
                if code == UInt8(ascii: "*"), next == UInt8(ascii: "/") {
                    regions.removeLast()
                    advance()
                }
            }
            advance()
        }
        return false
    }

    private mutating func shortInteger() -> UInt? {
        var end = i
        var value: UInt = 0
        while end < chars.codes.count {
            let byte = chars.codes[end]
            guard Self.isDigit(byte) else {
                if byte >= 128 || byte == UInt8(ascii: ".") || byte == UInt8(ascii: "_") || byte == UInt8(ascii: "%") { return nil }
                break
            }
            let (times, multiplyOverflow) = value.multipliedReportingOverflow(by: 10)
            let (sum, addOverflow) = times.addingReportingOverflow(UInt(byte - UInt8(ascii: "0")))
            guard !multiplyOverflow, !addOverflow else { return nil }
            value = sum
            end += 1
        }
        guard end > i else { return nil }
        col += end - i
        u16 += end - i
        i = end
        return value
    }

    private mutating func identifier() -> String {
        let start = i
        var s = ""
        while i < chars.codes.count && Lexer.isIdentifierPart(chars.codes[i]) { i += 1 }
        if i > start {
            s = String(decoding: chars.codes[start..<i], as: UTF8.self)
        }
        if i == start || (i < chars.codes.count && chars.codes[i] >= 128) {
            while i < chars.count && Lexer.isIdentifierPart(chars[i]) {
                s.append(chars[i])
                i += 1
            }
            u16 += s.utf16.count
        } else {
            u16 += i - start
        }
        col += i - start
        return s
    }

    private static func isPlainText(_ byte: UInt8) -> Bool {
        byte < 128 && byte != UInt8(ascii: "\"") && byte != UInt8(ascii: "\\") && byte != UInt8(ascii: "\n")
    }

    private mutating func appendPlainText(to text: inout String) {
        var end = i, pairs = 0
        while true {
            while end < chars.codes.count, Self.isPlainText(chars.codes[end]) { end += 1 }
            guard end < chars.codes.count, chars.codes[end] >= 128, !chars.isNewline(at: end) else { break }
            pairs += chars.utf16Count(at: end) - 1
            end += 1
        }
        guard end > i else { return }
        text.append(chars.text(i..<end))
        u16 += end - i + pairs
        col += end - i
        i = end
    }

    package mutating func tokens() throws -> [Token] {
        produced = []
        produced.reserveCapacity(chars.count / 3 + 1)
        while true {
            let byte = skipTrivia()
            let loc = Location(line: line, column: col, offset: u16)
            guard i < chars.count else {
                produced.append(Token(kind: .eof, loc: loc, end: u16))
                return produced
            }
            if byte.map(Lexer.isIdentifierStart) ?? chars[i].isLetter {
                let s = identifier()
                produced.append(Token(kind: .ident(s), loc: loc, end: u16))
            } else if byte.map(Lexer.isDigit) ?? chars[i].isNumber {
                if let value = shortInteger() {
                    produced.append(Token(kind: .number(Double(value), isInt: true), loc: loc, end: u16, integerMagnitude: value))
                    continue
                }
                var s = ""
                var isInt = true
                while i < chars.count, isNumber(at: i) || chars[i] == "_" || (chars[i] == "." && isInt && i + 1 < chars.count && isNumber(at: i + 1)) {
                    if chars[i] == "." { isInt = false }
                    if chars[i] != "_" { s.append(chars[i]) }
                    advance()
                }
                guard let v = Double(s) else {
                    if skipsInvalidCharacters { continue }
                    throw CompileError(message: "bad number \(s)", line: loc.line, column: loc.column)
                }
                if i < chars.count, chars[i] == "%", isPercentEnd(i + 1) {
                    advance()
                    produced.append(Token(kind: .string(s + "%"), loc: loc, end: u16))
                    continue
                }
                produced.append(Token(kind: .number(v, isInt: isInt), loc: loc, end: u16, integerMagnitude: isInt ? UInt(s) : nil))
            } else if byte == UInt8(ascii: "\""), atRawQuote {
                advance(); advance(); advance()
                if i < chars.count, chars.isNewline(at: i) { advance() }
                let contentLine = line
                let start = i
                while !atRawQuote {
                    guard i < chars.count else { throw CompileError(message: "unterminated \"\"\" string", line: loc.line, column: loc.column) }
                    advance()
                }
                var s = chars.text(start..<i)
                if s.utf8.contains(where: { $0 == 1 || $0 == 2 }) { s = String(s.map { $0 == "\u{1}" || $0 == "\u{2}" ? " " : $0 }) }
                advance(); advance(); advance()
                produced.append(Token(kind: .string(s), loc: loc, end: u16, contentLine: contentLine))
            } else if byte == UInt8(ascii: "\"") {
                advance()
                var s = ""
                var interpolations: [Location] = []
                while true {
                    appendPlainText(to: &s)
                    guard i < chars.count else { throw CompileError(message: "unterminated string", line: loc.line, column: loc.column) }
                    let code = chars.codes[i]
                    if code == UInt8(ascii: "\"") { advance(); break }
                    if code == UInt8(ascii: "\\") && i + 1 < chars.count {
                        let n = chars[i + 1]
                        let escapeLine = line, escapeColumn = col
                        advance(); advance()
                        switch n {
                        case "n": s.append("\n")
                        case "t": s.append("\t")
                        case "(":
                            interpolations.append(Location(line: line, column: col, offset: u16))
                            let start = i
                            guard scanInterpolation() else { throw CompileError(message: "unterminated string", line: loc.line, column: loc.column) }
                            s.append("\u{1}")
                            s.append(chars.text(start..<i))
                            s.append("\u{2}")
                            advance()
                        default:
                            if n.isASCII, n.isLetter || n.isNumber {
                                let code = n.unicodeScalars.first?.value ?? 0
                                warnings.append(CompileError(message: "\\\(n) is not a string escape: the backslash is dropped and the text keeps \"\(n)\". For a regular expression write \\\\\(n); for a character by its code use fromCodepoints([\(code)])", line: escapeLine, column: escapeColumn))
                            }
                            s.append(n)
                        }
                        continue
                    }
                    let isNewline = chars.isNewline(at: i)
                    s.append(chars[i])
                    advance()
                    if isNewline, spanningStrings.last?.offset != loc.offset { spanningStrings.append(loc) }
                }
                produced.append(Token(kind: .string(s), loc: loc, end: u16, interpolations: interpolations))
            } else {
                guard let byte, let match = symbol(byte) else {
                    if skipsInvalidCharacters {
                        advance()
                        continue
                    }
                    throw CompileError(message: "unexpected character '\(chars[i])'", line: loc.line, column: loc.column)
                }
                let length = match.utf8.count
                i += length
                col += length
                u16 += length
                produced.append(Token(kind: .symbol(match), loc: loc, end: u16))
            }
        }
    }

    private mutating func skipLine() {
        while i < chars.count {
            let start = i
            while i < chars.codes.count, chars.codes[i] < 128, chars.codes[i] != UInt8(ascii: "\n") { i += 1 }
            col += i - start
            u16 += i - start
            guard i < chars.count, chars.codes[i] >= 128, !chars.isNewline(at: i) else { return }
            advance()
        }
    }

    mutating func skipTrivia() -> UInt8? {
        while i < chars.count {
            if let byte = chars.byte(at: i) {
                switch byte {
                case UInt8(ascii: " "):
                    let start = i
                    repeat { i += 1 } while i < chars.codes.count && chars.codes[i] == UInt8(ascii: " ")
                    col += i - start
                    u16 += i - start
                    continue
                case 9...13, UInt8(ascii: ";"):
                    advance(allowRestart: true)
                    continue
                case UInt8(ascii: "/"): break
                default: return byte
                }
            } else {
                let character = chars[i]
                guard character.isWhitespace || character == ";" else { return nil }
                advance(allowRestart: true)
                continue
            }
            guard i + 1 < chars.count else { return UInt8(ascii: "/") }
            if chars.codes[i + 1] == UInt8(ascii: "/") {
                let start = u16
                skipLine()
                comments.append((start, u16))
                continue
            }
            if chars.codes[i + 1] == UInt8(ascii: "*") {
                let start = u16
                let opening = Location(line: line, column: col, offset: u16)
                advance(); advance()
                while i + 1 < chars.count && !(chars.codes[i] == UInt8(ascii: "*") && chars.codes[i + 1] == UInt8(ascii: "/")) { advance() }
                if i + 1 < chars.count {
                    advance(); advance()
                } else {
                    if i < chars.count { advance() }
                    restartPoints = nil
                    unclosedComment = opening
                }
                comments.append((start, u16))
                continue
            }
            return UInt8(ascii: "/")
        }
        return nil
    }
}

indirect enum ExprAST {
    case literal(Value)
    case ident(String, Location)
    case binding(String, Location)
    case enumCase(String, Location)
    case interpolation([ExprAST])
    case list([ExprAST])
    case record([(String, ExprAST)])
    case unary(UnaryOp, ExprAST)
    case binary(BinaryOp, ExprAST, ExprAST)
    case ternary(ExprAST, ExprAST, ExprAST)
    case field(ExprAST, String, Location? = nil)
    case index(ExprAST, ExprAST)
    case call(String, [ExprAST], Location)
    case lambda([String], ExprAST, Location)
    case awaitCall(name: String, args: [ExprAST], timeout: ExprAST?, loc: Location)
}

indirect enum StmtAST {
    case assign(String, ExprAST, Location)
    case compound(String, BinaryOp, ExprAST, Location)
    case toggle(String, Location)
    case append(String, ExprAST, Location)
    case remove(String, ExprAST, Location)
    case setField(String, ExprAST?, String, ExprAST, Location)
    case setIndex(String, ExprAST, ExprAST, Location)
    case emit(String, [ExprAST])
    case animate(Double, [StmtAST])
    case timer(LoomTimerKind, ExprAST?, ExprAST, TimerBinding, [StmtAST], Location)
    case cancelTimer(String, Location)
    case ifElse(ExprAST, [StmtAST], [StmtAST])
    case host(String, [ExprAST], Location)
    case local(String, ExprAST, mutable: Bool, Location, LoomType? = nil)
    case awaitStmt(name: String, args: [ExprAST], timeout: ExprAST?, loc: Location)
    case forEach(item: String, index: String?, items: ExprAST, body: [StmtAST], loc: Location)
    case tryCatch(body: [StmtAST], error: String?, catchBody: [StmtAST], loc: Location)
    case callAction(name: String, args: [ExprAST], loc: Location)
    case returnStmt(ExprAST?, Location)

    var expressions: [ExprAST] {
        let all: [ExprAST?]
        switch self {
        case let .assign(_, e, _), let .compound(_, _, e, _), let .append(_, e, _), let .remove(_, e, _), let .local(_, e, _, _, _), let .ifElse(e, _, _), let .forEach(_, _, e, _, _): all = [e]
        case let .setIndex(_, index, e, _): all = [index, e]
        case let .setField(_, index, _, e, _): all = [index, e]
        case let .timer(_, key, delay, _, _, _): all = [key, delay]
        case let .emit(_, args), let .host(_, args, _), let .callAction(_, args, _): return args
        case let .awaitStmt(_, args, timeout, _): all = args + [timeout]
        case let .returnStmt(e, _): all = [e]
        case .toggle, .cancelTimer, .animate, .tryCatch: return []
        }
        return all.compactMap { $0 }
    }

    var bodies: [[StmtAST]] {
        switch self {
        case let .animate(_, body), let .timer(_, _, _, _, body, _), let .forEach(_, _, _, body, _): return [body]
        case let .ifElse(_, then, otherwise): return [then, otherwise]
        case let .tryCatch(body, _, catchBody, _): return [body, catchBody]
        default: return []
        }
    }
}

enum ArgValue {
    case expr(ExprAST)
    case action([StmtAST])
}

struct Arg {
    var label: String?
    var value: ArgValue
    var loc: Location? = nil

    var isUnlabelledValue: Bool {
        guard label == nil, case let .expr(value) = value else { return false }
        if case .binding = value { return false }
        return true
    }
}

struct Modifier {
    var name: String
    var args: [Arg]
    var loc: Location
    var views: [ViewAST]? = nil
}

indirect enum ViewAST {
    case call(name: String, args: [Arg], children: [ViewAST]?, trailingAction: [StmtAST]?, modifiers: [Modifier], loc: Location)
    case conditional(ExprAST, [ViewAST], [ViewAST]?)
    case forEach(item: String, index: String?, items: ExprAST, key: ExprAST?, body: [ViewAST], modifiers: [Modifier], loc: Location)
    case inlineFor(item: String, index: String?, items: ExprAST, body: [ViewAST], loc: Location)
    case local(String, ExprAST, Location, LoomType? = nil)
    case content
    case slot(String, [ExprAST], [ViewAST]?, Location)
}

struct ComponentAST {
    var name: String
    var params: [(String, ExprAST?)]
    var body: [ViewAST]
    var paramTypes: [String: LoomType] = [:]
    var loc: Location
}

struct ActionFuncAST {
    var name: String
    var params: [String]
    var body: [StmtAST]
    var isAsync: Bool
    var loc: Location
}

struct PureBinding {
    var name: String
    var type: LoomType?
    var value: ExprAST
    var loc: Location
}

typealias PureFunction = (name: String, params: [String], body: ExprAST, loc: Location)

struct FileAST {
    var spans: [Int: Int] = [:]
    var imports: Set<String> = []
    var moduleImports: [ModuleImport] = []
    var constantNames: Set<String> = []
    var types: [String: TypeDeclaration] = [:]
    var stateTypes: [String: LoomType] = [:]
    var functionTypes: [String: FunctionTypes] = [:]
    var funcBindings: [String: [PureBinding]] = [:]
    var handlers: [(name: String, params: [String], body: [StmtAST], exclusive: Bool, loc: Location)] = []
    var sources: [(slot: String, call: String, args: [ExprAST], loc: Location)] = []
    var meta: [(key: String, value: ExprAST, loc: Location)] = []
    var requirements: [(name: String, loc: Location)] = []
    var shaders: [(name: String, source: String, loc: Location)] = []
    var title = ""
    var state: [(String, ExprAST, Location)] = []
    var components: [String: ComponentAST] = [:]
    var functions: [PureFunction] = []
    var actionFunctions: [String: ActionFuncAST] = [:]
    var actionReadings: [String: ActionFuncAST] = [:]
    var voxels: [(name: String, args: [Arg], loc: Location)] = []
    var gameAssets: [(keyword: String, name: String, args: [Arg], loc: Location)] = []
    var roots: [ViewAST] = []
}

extension CompileError {
    public func excerpt(in source: String, width: Int = 96) -> String? {
        CompileError.excerpt(source, line: line, column: column, width: width)
    }

    public static func excerpt(_ source: String, line: Int, column: Int, width: Int = 96) -> String? {
        guard line > 0, column > 0, width >= 16 else { return nil }
        var current = 1
        var text: [Character] = []
        for character in source {
            if character == "\n" || character == "\r\n" {
                if current == line { break }
                current += 1
                continue
            }
            if current == line { text += character == "\t" || character == "\r" ? [" "] : Lexer.columnCharacters(character) }
            if current > line { break }
        }
        guard current == line else { return nil }
        let caret = min(column - 1, text.count)
        var start = 0
        var end = text.count
        if text.count > width {
            start = max(0, caret - width / 2)
            end = min(text.count, start + width)
            start = max(0, end - width)
        }
        let lead = start > 0 ? "…" : ""
        let tail = end < text.count ? "…" : ""
        let number = String(line)
        let gutter = String(repeating: " ", count: number.count)
        let shown = lead + String(text[start..<end]) + tail
        let pad = String(repeating: " ", count: caret - start + lead.count)
        return "\(number) | \(shown)\n\(gutter) | \(pad)^"
    }
}
