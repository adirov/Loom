import Foundation
import LoomCompiler
import LoomCore
@_spi(LoomTools) import LoomUI

public protocol LoomEditingHost: LoomReadingHost {
    func bundledSource(of id: String) -> String?
    func writeScreen(id: String, source: String) throws
    func writeScreen(id: String, source: String, request: String) throws
    func revertScreen(id: String) throws
    func writeComponents(_ source: String) throws
    func writeComponents(_ source: String, request: String) throws
    func revertComponents() throws
    func writeDraft(id: String, source: String) -> Bool
    func history(id: String) throws -> LoomOverrideHistory
    func moveHistory(id: String, _ move: LoomOverrideHistory.Move) throws -> (history: LoomOverrideHistory, diff: String)
}

extension LoomEditingHost {
    public func bundledSource(of id: String) -> String? { nil }
    public func writeDraft(id: String, source: String) -> Bool { false }
    public func writeScreen(id: String, source: String, request: String) throws { try writeScreen(id: id, source: source) }
    public func revertComponents() throws { throw LoomToolError("this host has no user component library to remove") }
    public func writeComponents(_ source: String, request: String) throws { try writeComponents(source) }
    public func history(id: String) throws -> LoomOverrideHistory { throw LoomToolError("this host keeps no change history") }
    public func moveHistory(id: String, _ move: LoomOverrideHistory.Move) throws -> (history: LoomOverrideHistory, diff: String) { throw LoomToolError("this host keeps no change history") }
}

public class LoomEditingTools: LoomReadingTools {
    private let editingHost: LoomEditingHost

    public init(editing host: LoomEditingHost, contracts: Set<String> = LoomHostProfile.current.contractNames) {
        self.editingHost = host
        super.init(reading: host, contracts: contracts)
    }

    private static let editingCatalog = LoomToolSpec.Catalog("editing")
    public override class var specs: [LoomToolSpec] { editingCatalog.bound }

    func reviewChange(id: String, original: String, source: String, into report: inout [String: Any]) -> Bool {
        report["renderCheck"] = "skipped"
        report["note"] = "Render check did not run on this platform."
        return true
    }

    override func dispatch(_ name: String, _ args: [String: Any]) throws -> [String: Any] {
        switch name {
        case "loom_write_screen", "loom_edit_screen":
            let id = try screenId(args)
            let source = try name == "loom_write_screen" ? string(args, "source") : patched(id: id, args["edits"])
            var report = try check(source, id: id)
            report["installed"] = false
            guard report["errors"] == nil, report["contract"] == nil else { return report }
            let original = editingHost.draft(of: id) ?? editingHost.source(of: id)
            if editingHost.moduleImporters(of: id) == nil, let original {
                guard reviewChange(id: id, original: original, source: source, into: &report) else { return report }
            }
            guard args["dry_run"] as? Bool != true else { return report }
            guard original == (editingHost.draft(of: id) ?? editingHost.source(of: id)) else { throw LoomToolError("Screen changed during validation") }
            if args["apply"] as? Bool != true, editingHost.writeDraft(id: id, source: source) {
                return LoomEditingTools.drafted(id, report: report)
            }
            try editingHost.writeScreen(id: id, source: source, request: (args["request"] as? String) ?? "")
            var installed = applied(id, diff: report["diff"])
            installed["changes"] = report["changes"]
            installed["transaction"] = report["transaction"]
            installed["findings"] = report["findings"]
            if let renderCheck = report["renderCheck"] { installed["renderCheck"] = renderCheck }
            if let note = report["note"] { installed["note"] = note }
            return installed
        case "loom_revert_screen":
            let id = try screenId(args)
            let before = editingHost.source(of: id) ?? ""
            try editingHost.revertScreen(id: id)
            return applied(id, diff: LoomPortableAST.shortDiff(from: before, to: editingHost.source(of: id) ?? "", name: id))
        case "loom_history":
            return try editingHost.history(id: try historyId(args)).report
        case "loom_undo", "loom_redo", "loom_goto":
            let id = try historyId(args)
            if name == "loom_goto", let element = args["element"] as? String {
                guard let current = editingHost.source(of: id), editingHost.draft(of: id) == nil else { throw LoomToolError("Save the screen first") }
                var edit = ["op": "restore", "element": element, "prior": try historical(id, args, "version")]
                edit["property"] = args["property"] as? String
                let source = try (LoomCompilation.editSource ?? LoomElementSource.edit)(current, edit)
                return try dispatch("loom_edit_screen", ["id": id, "edits": [["old": current, "new": source]], "request": "Restore " + element, "apply": true])
            }
            if args["property"] != nil { throw LoomToolError("Specify an element to restore") }
            let move: LoomOverrideHistory.Move
            switch name {
            case "loom_undo": move = .undo(try count(args, "steps") ?? 1)
            case "loom_redo": move = .redo(try count(args, "steps") ?? 1)
            default:
                guard let version = try count(args, "version") else { throw LoomToolError("missing version; see loom_history") }
                move = .goto(version)
            }
            let moved = try editingHost.moveHistory(id: id, move)
            var out = moved.history.cursor
            out["diff"] = moved.diff
            return out
        case "loom_read_components":
            let source = editingHost.components()
            return ["source": source, "constants": LoomEditingTools.constantsReport(prelude: editingHost.prelude, components: source)]
        case "loom_write_components":
            let source = try string(args, "source")
            if let problem = Self.componentsProblem(source, host: editingHost) { throw LoomToolError(problem) }
            if args["dry_run"] as? Bool == true {
                let diff = LoomTextMerge.unifiedDiff(from: editingHost.components(), to: source, name: "components.loom") ?? ""
                return ["written": false, "components": LoomSyntax.components(source).map { $0.name }, "constants": LoomEditingTools.constants(in: source).map { $0.name }, "diff": diff]
            }
            let before = editingHost.components()
            try editingHost.writeComponents(source, request: (args["request"] as? String) ?? "")
            return applied(LoomOverrideHistory.componentsID, diff: LoomPortableAST.shortDiff(from: before, to: editingHost.components(), name: LoomOverrideHistory.componentsID))
        case "loom_revert_components":
            let before = editingHost.components()
            try editingHost.revertComponents()
            return applied(LoomOverrideHistory.componentsID, diff: LoomPortableAST.shortDiff(from: before, to: editingHost.components(), name: LoomOverrideHistory.componentsID))
        default:
            return try super.dispatch(name, args)
        }
    }

    func applied(_ id: String, diff: Any?) -> [String: Any] {
        var out = (try? editingHost.history(id: id))?.cursor ?? [:]
        out["diff"] = diff as? String ?? ""
        return out
    }

    func historical(_ id: String, _ args: [String: Any], _ key: String) throws -> String {
        guard let number = try count(args, key) else { throw LoomToolError("Missing " + key) }
        if number == 0, let source = editingHost.bundledSource(of: id) { return source }
        guard let version = try editingHost.history(id: id).version(number) else { throw LoomToolError("No such version") }
        return version.source
    }

    func historyId(_ args: [String: Any]) throws -> String {
        let id = try string(args, "id")
        guard id != LoomOverrideHistory.componentsID else { return id }
        let screen = try screenId(args)
        if let problem = editingHost.changeRefusal(id: screen) { throw LoomToolError(problem) }
        return screen
    }

    public static func componentsProblem(_ source: String, host: LoomReadingHost) -> String? {
        do {
            let libraries = host.overrideLibraries
            let document = try LoomCompilation.document(source + "\nText(\"\")", prelude: host.prelude, libraries: libraries, trust: host.overrideTrust)
            if let problem = libraries.violation(document, trust: host.overrideTrust) { return "components do not compile: \(problem)" }
            let asPrelude = try LoomCompilation.document("Text(\"\")", prelude: [host.prelude, source].compactMap { $0 }.joined(separator: "\n"), libraries: libraries, trust: host.overrideTrust)
            return libraries.violation(asPrelude, trust: host.overrideTrust).map { "components do not compile: \($0)" }
        } catch {
            return "components do not compile: \(error)"
        }
    }

    public static func constants(in source: String?) -> [(name: String, value: String)] {
        var found: [(name: String, value: String)] = []
        for line in (source ?? "").split(omittingEmptySubsequences: true, whereSeparator: \.isNewline) where line.hasPrefix("let ") {
            let declaration = line.dropFirst(4)
            guard let equals = declaration.firstIndex(of: "=") else { continue }
            let name = declaration[..<equals].trimmingCharacters(in: .whitespaces)
            let value = declaration[declaration.index(after: equals)...].trimmingCharacters(in: .whitespaces)
            guard let first = name.first, first.isLetter || first == "_", name.allSatisfy({ $0.isLetter || $0.isNumber || $0 == "_" }), !value.isEmpty else { continue }
            found.append((name, value))
        }
        return found
    }

    static func constantsReport(prelude: String?, components: String) -> [[String: String]] {
        let overridden = Dictionary(constants(in: components).map { ($0.name, $0.value) }, uniquingKeysWith: { _, last in last })
        return constants(in: prelude).map { constant in
            var entry = ["name": constant.name, "value": constant.value]
            if let value = overridden[constant.name] { entry["user"] = value }
            return entry
        }
    }

    static func drafted(_ id: String, report: [String: Any]) -> [String: Any] {
        var out: [String: Any] = ["installed": false, "draft": true, "id": id,
                                  "note": "Saved as the unapplied change in the open editor. The user applies it with Run; to apply it yourself when asked, call again with apply true."]
        out["transaction"] = report["transaction"]
        out["findings"] = report["findings"]
        out["changes"] = report["changes"]
        out["diff"] = report["diff"]
        return out
    }

    static func apply(_ edits: [[String: Any]], to base: String) throws -> String {
        try LoomPortableAST.apply(edits, to: base)
    }
}
