import LoomCore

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
