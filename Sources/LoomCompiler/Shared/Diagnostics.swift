import Foundation
import LoomCore

public struct CompileError: Error, CustomStringConvertible {
    public let message: String
    public let line, column: Int
    public var file: String? = nil
    public var strict = false
    public var fix: LoomSourceFix? = nil
    var isLocated = false
    package internal(set) var isViewlessModule = false
    public var description: String { "\(line):\(column): \(message)" }
    public var failure: LoomCompilationFailure { LoomCompilationFailure(message: message, line: line, column: column, file: file, fix: fix) }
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
            if current == line { text += character == "\t" || character == "\r" ? [" "] : LoomSyntax.columnCharacters(character) }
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

extension LoomSyntax {
    static func delimiterPieces(_ character: Character) -> [Character]? {
        let scalars = character.unicodeScalars
        guard scalars.count > 1, let first = scalars.first, first == "\"" || first == ")" else { return nil }
        return [Character(first)] + Array(String(String.UnicodeScalarView(scalars.dropFirst())))
    }

    static func columnCharacters(_ character: Character) -> [Character] {
        delimiterPieces(character) ?? [character]
    }

    static func isIdentifierPart(_ character: Character) -> Bool {
        guard let byte = character.asciiValue else { return character.isLetter || character.isNumber }
        return isIdentifierPart(byte)
    }

    static func isIdentifierPart(_ byte: UInt8) -> Bool {
        switch byte {
        case UInt8(ascii: "0")...UInt8(ascii: "9"), UInt8(ascii: "@")...UInt8(ascii: "Z"), UInt8(ascii: "_"), UInt8(ascii: "a")...UInt8(ascii: "z"): return true
        default: return false
        }
    }

    public static func range(_ source: String, line: Int, column: Int) -> NSRange {
        guard line > 0 else { return NSRange(location: 0, length: 0) }
        let utf8 = source.utf8
        var lineStart = utf8.startIndex
        for _ in 1..<line {
            guard let newline = utf8[lineStart...].firstIndex(of: 10) else {
                return NSRange(location: source.utf16.count, length: 1)
            }
            lineStart = utf8.index(after: newline)
        }
        return diagnosticRange(source[lineStart...], offset: lineStart.utf16Offset(in: source), column: column)
    }

    package static func diagnosticRanges(_ source: String, locations: [(line: Int, column: Int)]) -> [NSRange] {
        if locations.count <= 1 { return locations.map { range(source, line: $0.line, column: $0.column) } }
        let utf8 = source.utf8
        let textLength = source.utf16.count
        var lineStarts = [(index: utf8.startIndex, offset: 0)]
        var reachedEnd = false
        return locations.map { location in
            guard location.line > 0 else { return NSRange(location: 0, length: 0) }
            while lineStarts.count < location.line && !reachedEnd {
                guard let last = lineStarts.last, let newline = utf8[last.index...].firstIndex(of: 10) else {
                    reachedEnd = true
                    break
                }
                let start = utf8.index(after: newline)
                lineStarts.append((start, last.offset + source[last.index..<start].utf16.count))
            }
            guard location.line <= lineStarts.count else { return NSRange(location: textLength, length: 1) }
            let start = lineStarts[location.line - 1]
            return diagnosticRange(source[start.index...], offset: start.offset, column: location.column)
        }
    }

    private static func diagnosticRange(_ suffix: Substring, offset startOffset: Int, column: Int) -> NSRange {
        var offset = startOffset
        var start = suffix.startIndex
        var currentColumn = 1
        while start < suffix.endIndex {
            let character = suffix[start]
            if currentColumn >= column || character == "\n" || character == "\r\n" { break }
            offset += character.utf16.count
            currentColumn += columnCharacters(character).count
            suffix.formIndex(after: &start)
        }
        guard start < suffix.endIndex, suffix[start] != "\n", suffix[start] != "\r\n" else {
            return NSRange(location: offset, length: 1)
        }
        let character = suffix[start]
        let length = isIdentifierPart(character)
            ? suffix[start...].prefix(while: isIdentifierPart).utf16.count
            : character.utf16.count
        return NSRange(location: offset, length: length)
    }
}

public struct ShaderLanguageError: Error, Equatable, CustomStringConvertible {
    public let message: String
    public let line: Int
    public let column: Int

    public var description: String { "\(line):\(column): \(message)" }
}
