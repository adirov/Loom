import Foundation
import LoomCore

public struct CompileError: Error, CustomStringConvertible {
    public let message: String
    public let line, column: Int
    public var file: String? = nil
    public var strict = false
    public var fix: LoomSourceFix? = nil
    package internal(set) var isViewlessModule = false
    public var description: String { "\(line):\(column): \(message)" }
    public var failure: LoomCompilationFailure { LoomCompilationFailure(message: message, line: line, column: column, file: file, fix: fix) }
}

extension CompileError {
    public func excerpt(in source: String, width: Int = 96) -> String? {
        CompileError.excerpt(source, line: line, column: column, width: width)
    }

    public static func excerpt(_ source: String, line: Int, column: Int, width: Int = 96) -> String? {
        var reply = symbolQuery("excerpt", [.string(source), .int(line), .int(column), .int(width)])
        return reply.text()
    }
}

extension LoomSyntax {
    public static func range(_ source: String, line: Int, column: Int) -> NSRange {
        diagnosticRanges(source, locations: [(line, column)]).first ?? NSRange(location: 0, length: 0)
    }

    package static func diagnosticRanges(_ source: String, locations: [(line: Int, column: Int)]) -> [NSRange] {
        guard !locations.isEmpty else { return [] }
        let pairs: [Value] = locations.map { .list([.int($0.line), .int($0.column)]) }
        var reply = symbolQuery("ranges", [.string(source), .list(pairs)])
        return reply.items(minimum: 8) { $0.symbolRange() } ?? []
    }
}

public struct ShaderLanguageError: Error, Equatable, CustomStringConvertible {
    public let message: String
    public let line: Int
    public let column: Int

    public var description: String { "\(line):\(column): \(message)" }
}
