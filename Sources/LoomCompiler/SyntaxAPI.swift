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

    public static func components(_ source: String) -> [LoomComponentInfo] {
        var reply = symbolQuery("headers", [.string(source)])
        return reply.items(minimum: 8) { input -> LoomComponentInfo? in
            guard let name = input.text(), let parameters = input.items(minimum: 4, { $0.text() }) else { return nil }
            return LoomComponentInfo(name: name, parameters: parameters)
        } ?? []
    }
}
