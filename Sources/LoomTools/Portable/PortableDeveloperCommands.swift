import Foundation
import LoomCompiler
@_spi(LoomTools) import LoomCore
@_spi(LoomTools) import LoomUI

public enum LoomPortableFind {
    public static func matchingStrings(_ query: String, in table: [String: String], limit: Int = 15) -> [(key: String, value: String)] {
        guard let data = try? LoomToolRequest.run("matches", ["query": query, "strings": table, "limit": limit]),
              let pairs = try? JSONDecoder().decode([[String]].self, from: data) else { return [] }
        return pairs.compactMap { $0.count == 2 ? ($0[0], $0[1]) : nil }
    }
}

public enum LoomPortableAST {
    public static let maxDiffLines = 80
    public static let maxEdits = 64

    public static func shortDiff(from old: String, to new: String, name: String) -> String {
        guard old != new else { return "" }
        guard let diff = LoomTextMerge.unifiedDiff(from: old, to: new, name: name + ".loom") else {
            return "the change is too large to diff"
        }
        let lines = LoomTextMerge.lines(diff)
        guard lines.count > maxDiffLines else { return diff }
        return lines.prefix(maxDiffLines).joined(separator: "\n") + "\n… \(lines.count - maxDiffLines) more diff lines"
    }

    public static func apply(_ edits: [[String: Any]], to base: String) throws -> String {
        struct Plan: Decodable {
            let source: String
            let operation: [String: String]?
            let fallback: String?
            let next: Int
        }
        var text = base
        var index = 0
        while index < edits.count {
            let request: [String: Any] = ["source": text, "edits": edits, "index": index]
            let plan = try JSONDecoder().decode(Plan.self, from: LoomToolRequest.run("edits", request))
            text = plan.source
            index = plan.next
            if let operation = plan.operation {
                do { text = try (LoomCompilation.editSource ?? LoomElementSource.edit)(text, operation) }
                catch {
                    guard let fallback = plan.fallback else { throw error }
                    text = fallback
                }
            }
        }
        guard text != base else { throw LoomToolError("the edits change nothing") }
        return text
    }

    public static func edit(
        file: URL,
        edits: [[String: String]],
        output: URL? = nil,
        profile: LoomHostProfile = .current,
        libraries: [LoomLibrary] = [],
        registry providedRegistry: LoomLibraries? = nil,
        trust: LoomTrust = .app,
        theme: LoomThemeVocabulary? = nil,
        compile providedCompile: ((URL, String) throws -> Document)? = nil
    ) throws -> (diff: String, source: String) {
        let base = try String(contentsOf: file, encoding: .utf8)
        guard !edits.isEmpty, edits.allSatisfy({ $0["op"] != nil }) else {
            throw LoomToolError("Expected structural operations")
        }
        let source = try apply(edits, to: base)
        if let providedCompile {
            _ = try providedCompile(file, source)
        } else {
            let baseRegistry = providedRegistry ?? LoomPortableCheck.buildRegistry(profile: profile, libraries: libraries)
            let registry = try LoomPortableCheck.fixtureRegistry(for: file, base: baseRegistry)
            let prelude = try LoomCompiler.PreparedPrelude(profile.prelude ?? "")
            _ = try LoomPortableCheck.compileScreen(file, source: source, prelude: prelude, registry: registry, trust: trust, theme: theme)
        }
        let diff = shortDiff(from: base, to: source, name: file.deletingPathExtension().lastPathComponent)
        if let output {
            let target = output.standardizedFile
            let original = file.standardizedFile
            guard target.pathExtension == "loom", !FileManager.default.fileExists(atPath: target.path) || target == original else {
                throw LoomToolError("Choose a new .loom file or the original screen")
            }
            guard try String(contentsOf: file, encoding: .utf8) == base else {
                throw LoomToolError("The screen changed")
            }
            try source.write(to: target, atomically: target.deletingLastPathComponent().allowsAtomicWrites, encoding: .utf8)
        }
        return (diff: diff, source: source)
    }
}
