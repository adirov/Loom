import CLoomBridge
import LoomBridge
import Foundation
import LoomCore

public enum LoomDocCatalog {
    struct PageDocs {
        var views: [String: String] = [:]
        var modifiers: [String: String] = [:]
        var locations: [String: (topic: String, section: String)] = [:]
    }

    static let pageDocs: PageDocs = parsePages(LoomDocs.symbolPages.map { ($0, LoomDocs.page($0) ?? "") })
    static var languageViewDocs: [String: String] { pageDocs.views }
    static var languageModifierDocs: [String: String] { pageDocs.modifiers }
    public static func extractPermission(from function: LoomFunction) -> String? {
        var output = symbolQuery("permission", [.string(function.permission ?? ""), .string(function.summary)])
        return output.optionalText()
    }

    static func entries(_ library: LoomLibrary, at index: Int = 0, editor: LoomBridgeObject? = nil, function: Int = -1,
                        single: LoomFunction? = nil, shapes: [LoomCompletionHints.RecordShape] = []) -> [LoomDocEntry] {
        let source: Value
        if editor != nil { source = .int(index) }
        else {
            guard let bytes = try? JSONSerialization.data(withJSONObject: library.manifest(single.map { [$0] } ?? library.functions)) else { return [] }
            source = .string(String(decoding: bytes, as: UTF8.self))
        }
        let bytes = LoomRustPacket(.list([source, .int(function)])).bytes
        let reply = try? withExtendedLifetime(editor) { try loom_library_docs(editor?.id ?? 0, bytes, bytes.count).bytes() }
        var reader = LoomRustReader(reply ?? [])
        return reader.items { r in
            let function = r.optionalText()
            return r.completionEntry(library.name, function, shapes)
        } ?? []
    }

    public static func entry(for function: LoomFunction, library: LoomLibrary, recordShapes: [LoomCompletionHints.RecordShape] = []) -> LoomDocEntry {
        entries(library, single: function, shapes: recordShapes).last ?? LoomDocEntry(name: function.name, category: library.name,
            kind: LoomDocEntry.Kind(rawValue: function.kind.name) ?? .pure, signature: function.name, summary: function.summary)
    }

    public static func libraryEntry(_ library: LoomLibrary) -> LoomDocEntry {
        entries(library, function: -2).first ?? LoomDocEntry(name: library.name, category: "Libraries", kind: .library,
                                                                            signature: library.name, summary: library.summary)
    }

    struct Prelude: Equatable {
        let source, host, docs: String

        init(_ source: String) {
            let profile = LoomHostProfile.current
            self.source = source
            host = profile.name
            docs = profile.preludeDocs ?? ""
        }

        static func == (lhs: Self, rhs: Self) -> Bool {
            LoomCompletion.identical(lhs.source, rhs.source)
                && LoomCompletion.identical(lhs.host, rhs.host)
                && LoomCompletion.identical(lhs.docs, rhs.docs)
        }
    }

    public static func preludeEntries(from prelude: String) -> [LoomDocEntry] {
        preludeEntries(Prelude(prelude))
    }

    static func preludeEntries(_ input: Prelude) -> [LoomDocEntry] {
        var data = symbolQuery("prelude", [.string(input.source), .string(input.host), .string(input.docs)])
        return data.items { input -> LoomDocEntry? in
            guard let name = input.text(), let signature = input.text(), let params = input.parameterDocs(),
                  let summary = input.text(), let detail = input.text() else { return nil }
            let example = input.optionalText(), insert = input.optionalText()
            guard let range = input.symbolRange(), let snippet = input.text() else { return nil }
            return LoomDocEntry(name: name, qualifiedName: name, category: "Prelude", kind: .component, signature: signature,
                                parameters: params, summary: summary, detail: detail, example: example, insertTemplate: insert,
                                sourceLocation: .prelude(symbol: name, range: range, snippet: snippet))
        } ?? []
    }

    private struct Entry: Decodable {
        struct Parameter: Decodable {
            let name, label: String
            let type, `default`, summary: String?

            var doc: LoomParameterDoc {
                LoomParameterDoc(name: name, type: type, defaultValue: `default`,
                                 optional: `default` != nil || label.hasPrefix(name + "?"), summary: summary)
            }
        }

        let name, badge, signature, category, summary, insert: String
        let detail, example, returnType, trust, topic, section: String?
        let parameters: [Parameter]

        func doc(_ kind: LoomDocEntry.Kind) -> LoomDocEntry {
            let qualified = kind == .modifier ? "." + name : name
            let location: LoomDocSource?
            let body: String?
            switch kind {
            case .view, .modifier:
                body = kind == .view ? languageViewDocs[name] : languageModifierDocs[name]
                location = pageDocs.locations[qualified].map { .languageDoc(topic: $0.topic, section: $0.section) }
                    ?? (kind == .view ? .languageDoc(topic: "views", section: "Index") : .languageDoc(topic: "reference", section: "Properties"))
            case .stdlib:
                body = detail
                location = .languageDoc(topic: "stdlib", section: "Standard library")
            case .timer:
                body = detail
                location = .languageDoc(topic: "state", section: "Timers")
            case .type:
                body = detail
                location = .languageDoc(topic: "language", section: "Typed records and enums")
            default:
                body = detail
                if let topic, let section { location = .languageDoc(topic: topic, section: section) }
                else { location = nil }
            }
            return LoomDocEntry(name: name, qualifiedName: qualified, category: category, kind: kind, signature: signature,
                                parameters: parameters.map(\.doc), returnType: returnType, access: trust == "public" ? .public : nil,
                                summary: summary, detail: body, example: example, insertTemplate: insert, sourceLocation: location)
        }
    }

    private static let entries: [LoomDocEntry.Kind: [LoomDocEntry]] = {
        do {
            let reply = try CompilerReply.request(["operation": "catalog", "source": ""])
            guard let bytes = reply.document else { return [:] }
            let decoder = JSONDecoder()
            let docs = try bytes.split(separator: 10).map { line -> LoomDocEntry in
                let entry = try decoder.decode(Entry.self, from: line)
                guard let kind = LoomDocEntry.Kind(rawValue: entry.badge) else { throw CocoaError(.coderReadCorrupt) }
                return entry.doc(kind)
            }
            return Dictionary(grouping: docs, by: \.kind)
        } catch {
            assertionFailure("Invalid bundled Loom documentation \(error)")
            return [:]
        }
    }()

    public static let viewEntries = entries[.view] ?? []
    public static let modifierEntries = entries[.modifier] ?? []
    public static let stdlibEntries = entries[.stdlib] ?? []
    public static let timerEntries = entries[.timer] ?? []
    public static let builtinTypeEntries = entries[.type] ?? []
    public static let keywordEntries = entries[.keyword] ?? []

    public static let cancelTimerEntry = LoomDocEntry(
        name: "cancel",
        qualifiedName: "TimerHandle.cancel",
        category: "Timers",
        kind: .action,
        signature: "handle.cancel()",
        access: .public,
        summary: "Cancels a scheduled after, every, debounce, or throttle timer handle.",
        detail: "Stops the timer referenced by handle if still pending or repeating. Safe to call on nil or already-finished handles.",
        example: "clock.cancel()",
        insertTemplate: "cancel()",
        sourceLocation: .languageDoc(topic: "state", section: "Timers")
    )

    static func parsePages(_ pages: [(topic: String, markdown: String)]) -> PageDocs {
        var docs = PageDocs()
        let sources: [Value] = pages.map { .list([.string($0.topic), .string($0.markdown)]) }
        var reply = Documentation.request("descriptions", [.list(LoomSyntax.views.map(Value.string)), .list(sources)])
        guard let count = reply.count() else { return docs }
        for _ in 0..<count {
            guard let name = reply.text(), let topic = reply.text(), let heading = reply.text(), let body = reply.text(),
                  let view = reply.byte() else { return PageDocs() }
            if view != 0 { docs.views[name] = body } else { docs.modifiers[name] = body }
            docs.locations[view != 0 ? name : "." + name] = (topic, heading)
        }
        return docs
    }

    static func parsePreludeTable(_ markdown: String) -> [String: String] {
        var result = symbolQuery("table", [.string(markdown)])
        return Dictionary(result.pairs() ?? [], uniquingKeysWith: { first, _ in first })
    }

    static func splitTableRow(_ line: String) -> [String] {
        var result = symbolQuery("cells", [.string(line)])
        return result.items { $0.text() } ?? []
    }
}

extension LoomRustReader {
    mutating func completionEntry(_ library: String? = nil, _ function: String? = nil, _ shapes: [LoomCompletionHints.RecordShape] = []) -> LoomDocEntry? {
        guard let name = text(), let type = text(), let kind = LoomDocEntry.Kind(rawValue: type),
              let signature = text(), let category = text(), let params = parameterDocs() else { return nil }
        let returns = optionalText(), access = byte().flatMap(LoomAccess.init(rawValue:)), permission = optionalText()
        guard let summary = text(), let detail = text() else { return nil }
        let example = optionalText(), insert = optionalText()
        let source: LoomDocSource, shape: String?
        if let library {
            guard byte() == 0 else { return nil }
            source = .library(name: library, function: function)
            shape = LoomCompletionHints.recordShape(for: returns, in: shapes)
        } else {
            guard byte() == 1, let range = symbolRange() else { return nil }
            source = .document(range)
            shape = optionalText()
        }
        return LoomDocEntry(name: name, qualifiedName: function ?? library ?? name, category: category, kind: kind, signature: signature,
                            parameters: params, returnType: returns, returnShape: shape, access: access, permission: permission,
                            summary: summary, detail: detail, example: example, insertTemplate: insert, sourceLocation: source)
    }
}
