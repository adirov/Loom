import Foundation
import LoomBridge

struct EditorToken: Decodable {
    let kind: String, value: String?, start: [Int], end: Int, interpolations: [[Int]]

    func token(_ offset: Int, _ line: Int) throws -> Token {
        func location(_ raw: [Int]) throws -> Location {
            guard raw.count == 3 else { throw LoomBridgeError.failed }
            return Location(line: line + raw[0] - 1, column: raw[1], offset: raw[2] + offset)
        }
        let type: TokenKind
        switch (kind, value) {
        case ("id", let name?): type = .ident(name)
        case ("string", let text?): type = .string(text)
        case ("symbol", let symbol?): type = .symbol(symbol)
        case ("int", let n?), ("number", let n?):
            guard let number = Double(n) else { throw LoomBridgeError.failed }
            type = .number(number, isInt: kind == "int")
        case ("end", nil): type = .eof
        default: throw LoomBridgeError.failed
        }
        return try Token(kind: type, loc: location(start), end: end + offset, interpolations: interpolations.map(location))
    }
}

package typealias Lexer = RustTokenStream

package struct RustTokenStream {
    struct RestartPoint { let offset, line, tokenIndex: Int }
    private let source: String, offset: Int, firstLine: Int, points: Bool
    package private(set) var produced = [Token]()
    private(set) var restartPoints: [RestartPoint]?, unclosedComment: Bool?
    private(set) var comments = [(Int, Int)](), spanningStrings = [Location]()
    var line: Int { produced.last?.loc.line ?? firstLine }

    package init(_ source: some StringProtocol, offsetBase: Int = 0, line: Int = 1, recordRestartPoints: Bool = false) {
        (self.source, offset, firstLine, points) = (String(source), offsetBase, line, recordRestartPoints)
    }

    package mutating func tokens() throws -> [Token] {
        let scan = try CompilerReply.request(["operation": "lex", "source": source, "points": points])
        produced = try scan.tokens?.map { try $0.token(offset, firstLine) } ?? []
        comments = scan.comments?.compactMap { $0.count == 2 ? ($0[0] + offset, $0[1] + offset) : nil } ?? []
        spanningStrings = scan.spanning?.compactMap { $0.count == 3 ? Location(line: $0[0] + firstLine - 1, column: $0[1], offset: $0[2] + offset) : nil } ?? []
        if let error = scan.lexFailure { throw error.error }
        guard produced.last?.kind == .eof else { throw LoomBridgeError.refused }
        restartPoints = scan.points?.compactMap { $0.count == 3 ? RestartPoint(offset: $0[0] + offset, line: firstLine + $0[1] - 1, tokenIndex: $0[2]) : nil }
        if scan.result == false { unclosedComment = true }
        if !points || unclosedComment != nil { restartPoints = nil }
        return produced
    }
}

extension LoomSyntax {
    package static func lexed(_ source: String) -> (tokens: [Token], comments: [(Int, Int)]) {
        guard let scan = try? CompilerReply.request(["operation": "syntax", "source": source]) else { return ([], []) }
        return ((try? scan.tokens?.map { try $0.token(0, 1) }) ?? [], scan.comments?.compactMap { $0.count == 2 ? ($0[0], $0[1]) : nil } ?? [])
    }

    static func lexerPartial(_ source: some StringProtocol) -> [Token] { lexed(String(source)).tokens.filter { $0.kind != .eof } }
}
