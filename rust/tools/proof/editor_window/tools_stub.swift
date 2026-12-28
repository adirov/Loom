// The rest of LoomTools the files read: DocDetail (its initializer is not one of the files ported here, so a plain one stands in for it),
// EditorEntryRow of CompletionPopup.swift without its completion items, and the colors of the code that CodeEditorInk reads.
import Foundation
import LoomCompiler
import LoomCore

struct DocDetail: Equatable {
    struct Badge: Equatable {
        let text: String
        let tint: EditorTint
    }

    let title: String
    let kind: Badge
    let trust: Badge?
    let category: String
    let signature: String
    let body: String
    let parameters: [EditorTextRun]?
    let returns: [EditorTextRun]?
    let example: String?
    let snippet: String?

    init(_ doc: LoomDocEntry) {
        title = doc.qualifiedName
        kind = Badge(text: doc.kind.badgeText, tint: EditorTint(doc.kind))
        trust = doc.trustDisplay.map { Badge(text: $0, tint: EditorTint(access: doc.access, permission: doc.permission)) }
        category = doc.kind.rawValue.uppercased()
        signature = doc.name + "(" + doc.parameters.map(\.displayLabel).joined(separator: ", ") + ")"
        body = doc.summary
        parameters = doc.parameters.isEmpty ? nil : [EditorTextRun(doc.parameters.map(\.displayLabel).joined(separator: ", "), .code)]
        returns = doc.returnType.map { [EditorTextRun($0, .code, .secondary), EditorTextRun($0.isEmpty ? "" : "!", .strongCode, .accent, underlined: true), EditorTextRun("?", .plain, .tertiary)] }
        example = doc.insertTemplate
        snippet = doc.permission
    }
}

struct EditorEntryRow {
    let badge: String
    let tint: EditorTint
    let summary: String
    let access: LoomAccess?
    let permission: String?

    var trustLabel: String? {
        if let permission, !permission.isEmpty { return permission }
        guard let access, access != .public else { return nil }
        return access.name
    }

    init(_ entry: LoomDocEntry) {
        badge = entry.kind.badgeText
        tint = EditorTint(entry.kind)
        summary = entry.summary
        access = entry.access
        permission = entry.permission
    }
}

extension EditorEntryRow {
    var trust: DocDetail.Badge? {
        trustLabel.map { DocDetail.Badge(text: $0, tint: EditorTint(access: access, permission: permission)) }
    }
}

enum LoomCodeToken { enum Kind { case plain } }
enum CodeColors {
    static func text(dark: Bool) -> EditorDesignPalette.ColorValue { .init(0) }
    static func token(_ kind: LoomCodeToken.Kind, dark: Bool) -> EditorDesignPalette.ColorValue { .init(0) }
}
