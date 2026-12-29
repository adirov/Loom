import Foundation
import LoomCompiler
import LoomCore
@_spi(LoomTools) import LoomUI

public enum LoomCheckFix {
    static let rounds = 20

    public static func run<Report>(_ source: String, _ first: Report, issues: (Report) -> [LoomCheckIssue], check: (String) -> Report) -> (text: String, report: Report, repaired: [LoomCheckIssue]) {
        var text = source, report = first, repaired: [LoomCheckIssue] = []
        for _ in 0..<rounds {
            let known = issues(report), repairable = known.filter { $0.fix != nil }
            guard !repairable.isEmpty, !known.contains(where: \.isError) else { break }
            var isBetter = false
            for batch in [repairable] + (repairable.count > 1 ? repairable.map { [$0] } : []) where !isBetter {
                let next = LoomSourceFix.apply(batch.compactMap(\.fix), to: text)
                guard next.text != text else { continue }
                let checked = check(next.text), left = issues(checked)
                guard left.count < known.count, !left.contains(where: \.isError) else { continue }
                (text, report, isBetter) = (next.text, checked, true)
                repaired += batch.filter { $0.fix.map(next.applied.contains) == true }
            }
            guard isBetter else { break }
        }
        return (text, report, repaired)
    }

    public static func repair(_ source: String, file: String, compile: (String) throws -> Void) -> (text: String, report: [LoomCheckIssue], repaired: [LoomCheckIssue]) {
        run(source, findings(source, file: file, compile: compile), issues: { $0 }) { findings($0, file: file, compile: compile) }
    }

    public static func findings(_ source: String, file: String, compile: (String) throws -> Void) -> [LoomCheckIssue] {
        do {
            return try LoomCompilation.capturingWarnings { try compile(source) }.1.map { LoomCheckIssue($0, file: file, severity: "warning") }
        } catch {
            return [LoomCheckIssue(error as? LoomCompilation.Failure ?? LoomCompilation.Failure(message: "\(error)"), file: file, severity: "error")]
        }
    }
}
