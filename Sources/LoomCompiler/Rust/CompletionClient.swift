import CLoomBridge
import Foundation
import LoomBridge
import LoomCore

extension LoomLibrary {
    func manifest(_ functions: [LoomFunction]) -> [String: Any] {
        let items: [[String: Any]] = functions.map { f in
            let details = zip(f.parameters, f.parameterTypes).map { ["name": $0, "type": $1] }
            return ["name": f.name, "parameters": f.parameters, "parameterDetails": details, "optional": f.optional,
                    "kind": f.kind.name, "access": f.access.name, "returnType": f.returnType as Any,
                    "summary": f.summary, "permission": f.permission as Any, "examples": [f.example].compactMap { $0 }]
        }
        return ["name": name, "functions": items, "summary": summary]
    }
}

extension LoomCompletionData {
    func makeEditorIndex() -> LoomBridgeObject? {
        let host = LoomHostProfile.current
        let functions = libraries.map { $0.manifest($0.functions) }
        let points: [[String: Any]] = pluginExtensionPoints.map { ["name": $0.name, "signature": $0.signature, "summary": $0.summary, "access": $0.access?.rawValue as Any] }
        let choices = hints.stringChoices.mapValues { ["detail": $0.detail, "values": $0.values] as [String: Any] }
        let options: [String: Any] = ["name": host.name, "prelude": prelude as Any, "docs": host.preludeDocs as Any,
            "colors": colorTokens, "fonts": fontStyles, "images": images, "keys": localizationKeys, "libraries": functions,
            "trust": trust.rawValue, "grants": grantedPermissions.map(Array.init) as Any, "points": points,
            "libraryOrder": hints.libraryOrder, "stringChoices": choices]
        guard let data = try? JSONSerialization.data(withJSONObject: options) else { return nil }
        let input = Array(data)
        return try? LoomBridgeObject(loom_completion_index(0, input, input.count))
    }
}

struct EditorRequest {
    let index: LoomCompletionIndex, symbols: DocumentSymbols, data: LoomCompletionData
    let cursor: Int
    var reader: LoomRustReader

    init?(_ command: String, _ source: String, _ at: Int, _ data: LoomCompletionData) {
        let index = LoomCompletionIndex.shared(for: data)
        let symbols = data.documentSymbols(for: source)
        guard let handle = index.editor, let doc = symbols.document else { return nil }
        cursor = max(0, min(at, source.utf16.count))
        let query = LoomRustPacket(.list([.int(Int(bitPattern: UInt(handle.id))), .int(Int(bitPattern: UInt(doc.id))),
            .int(cursor), .int(Int(data.trust.rawValue)), data.sourceID.map(Value.string) ?? .null,
            .bool(data.moduleResolver != nil), .string(command)]))
        guard let bytes = try? withExtendedLifetime((handle, doc), { try CompilerReply.run([0] + query.bytes, modules: data.moduleResolver) }) else { return nil }
        (self.index, self.symbols, self.data, reader) = (index, symbols, data, LoomRustReader(bytes))
    }

    func entry(_ r: inout LoomRustReader) -> LoomDocEntry? {
        guard let name = r.text(), let type = r.text(), let kind = LoomDocEntry.Kind(rawValue: type),
              let signature = r.text(), let category = r.text(), let params = r.parameterDocs() else { return nil }
        let returns = r.optionalText(), access = r.byte().flatMap(LoomAccess.init(rawValue:)), permission = r.optionalText()
        guard let summary = r.text(), let detail = r.text() else { return nil }
        let example = r.optionalText(), insert = r.optionalText()
        guard let origin = r.byte() else { return nil }
        if origin == 2 {
            guard let library = r.text(), let function = r.text() else { return nil }
            return LoomDocEntry(name: name, qualifiedName: function, category: category, kind: kind, signature: signature,
                                parameters: params, returnType: returns, returnShape: LoomCompletionHints.recordShape(for: returns, in: data.hints.recordShapes),
                                access: access, permission: permission, summary: summary, detail: detail, example: example, insertTemplate: insert,
                                sourceLocation: .library(name: library, function: function))
        }
        let source = origin == 1 ? r.symbolRange().map(LoomDocSource.document) : nil
        if category.hasPrefix("Module · ") {
            let path = String(category.dropFirst("Module · ".count))
            let head = signature.hasPrefix("let ") ? signature.dropFirst(4) : signature[...]
            let qualified = String(head.prefix { $0 != "(" })
            return LoomDocEntry(name: name, qualifiedName: qualified, category: category, kind: kind, signature: signature,
                                parameters: params, returnType: returns, summary: summary, insertTemplate: insert,
                                sourceLocation: .module(path: path, symbol: name))
        }
        if category == "Extension Points" { return data.pluginExtensionPoints.first { $0.name == name } }
        if category == "This Document", source == nil {
            if let doc = symbols.allDocEntries().first(where: { $0.name == name && $0.kind == kind }) { return doc }
        }
        if kind == .modifier, let doc = index.modifierDocs[name] { return doc }
        if source == nil, let doc = index.docByName[name], doc.kind == kind, doc.signature == signature { return doc }
        return LoomDocEntry(name: name, qualifiedName: kind == .token ? "." + name : name, category: category, kind: kind,
                            signature: signature, parameters: params, returnType: returns, access: access, permission: permission,
                            summary: summary, detail: detail, example: example, insertTemplate: insert, sourceLocation: source)
    }

    func completion() -> (NSRange, [LoomCompletionItem])? {
        var input = reader
        guard let range = input.symbolRange(), let items = input.items(minimum: 20, { r -> LoomCompletionItem? in
            guard let label = r.text(), let insert = r.text(), let detail = r.text(), let type = r.text(),
                  let kind = LoomCompletionItem.Kind(rawValue: type), let again = r.byte(), let doc = entry(&r) else { return nil }
            let signature = kind == .string && doc.category != "Extension Points" ? "\"\(label)\"" : doc.signature
            return LoomCompletionItem(label: label, insert: insert, detail: detail, kind: kind, signature: signature,
                                      summary: doc.summary, access: doc.access, permission: doc.permission,
                                      doc: doc, retriggerCompletion: again != 0)
        }) else { return nil }
        return (range, items)
    }
}
