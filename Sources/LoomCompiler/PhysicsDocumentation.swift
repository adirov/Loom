import Foundation
import LoomCore

extension LoomDocCatalog {
    static func physicsLabels(for call: String) -> Set<String> {
        var input = symbolQuery("labels", [.string(call)])
        return Set(input.items { $0.text() } ?? [])
    }

    static func physicsParameters(_ call: String) -> [LoomParameterDoc] {
        var input = symbolQuery("parameters", [.string(call)])
        return input.parameterDocs() ?? []
    }

    static func physicsLabel(_ call: String, _ label: String) -> LoomDocEntry? {
        var input = symbolQuery("field", [.string(call), .string(label)])
        guard let signature = input.text(), let summary = input.text(), let game = input.byte() else { return nil }
        let source = game == 0 ? LoomDocSource.languageDoc(topic: "physics", section: "Physics") : .languageDoc(topic: "game", section: "Game core (Loom2D and Loom3D)")
        return LoomDocEntry(name: label, qualifiedName: "\(call).\(label)", category: "Physics", kind: .field,
                            signature: signature, summary: summary, sourceLocation: source)
    }

    static func physicsKind(_ call: String, label: String?, name: String) -> LoomDocEntry? {
        var input = symbolQuery("kind", [.string(call), .string(label ?? ""), .string(name)])
        guard let summary = input.text() else { return nil }
        return LoomDocEntry(name: name, qualifiedName: ".\(name)", category: "Physics", kind: .enumCase,
                            signature: ".\(name)", summary: summary, sourceLocation: .languageDoc(topic: "physics", section: "Physics"))
    }
}
