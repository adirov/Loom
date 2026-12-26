public struct LoomCompilationFailure: Error, CustomStringConvertible {
    public let message: String
    public let line: Int
    public let column: Int
    public let transient: Bool
    public let fix: LoomSourceFix?

    public init(message: String, line: Int = 0, column: Int = 0, transient: Bool = false, fix: LoomSourceFix? = nil) {
        (self.message, self.line, self.column, self.transient, self.fix) = (message, line, column, transient, fix)
    }

    public var description: String { line > 0 ? "\(line):\(column): \(message)" : message }
}
