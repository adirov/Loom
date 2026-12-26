import Foundation
import LoomCompiler
import LoomCore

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

    struct Change {
        let file: URL
        let before: Data
        let after: Data
        let diff: String

        init?(_ file: URL, from old: String, to new: String) {
            guard old != new, let data = try? Data(contentsOf: file) else { return nil }
            let mark = data.dropLast(old.utf8.count)
            guard mark.isEmpty || Array(mark) == [0xEF, 0xBB, 0xBF], data.dropFirst(mark.count).elementsEqual(old.utf8) else { return nil }
            (self.file, before, after) = (file, data, mark + Data(new.utf8))
            diff = LoomPortableAST.shortDiff(from: old, to: new, name: file.deletingPathExtension().lastPathComponent)
        }

        func write(inside folder: URL) throws {
            let target = file.resolvedFile, root = folder.resolvedFile.path
            guard target.path.hasPrefix(root.hasSuffix("/") ? root : root + "/") else { throw LoomToolError("it is a link that leads out of \(folder.path)") }
            guard try Data(contentsOf: target) == before else { throw LoomToolError("it changed during the check") }
            try after.write(to: target, options: target.deletingLastPathComponent().allowsAtomicWrites ? .atomic : [])
        }
    }
}
