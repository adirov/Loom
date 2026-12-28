import CLoomBridge
import Foundation

public enum LoomTextMenuKind: Equatable {
    case anywhere, linksOrSelection

    public static func of(_ element: Element, hasLinks: () -> Bool) -> Self? {
        func inheritsLink() -> Bool {
            guard hasLinks() else { return false }
            var parent = element.parent
            while let current = parent { if current.style.onLink != nil { return true }; parent = current.parent }
            return false
        }
        let local = element.style.onLink != nil
        let kind = loom_text_menu_kind(element.kind == .text, element.style.hidden, local, !local && element.kind == .text && !element.style.hidden && inheritsLink(), element.style.selectable)
        return kind == 1 ? .anywhere : kind == 2 ? .linksOrSelection : nil
    }
}

public struct LoomTextMenuSelection {
    public let range: NSRange?, text: String, linkText: String?, attributedRange: NSRange?

    public init?(kind: LoomTextMenuKind, string: NSString, selected: NSRange?, hasLink: Bool, linkRange: NSRange?, linkHeader: String?,
                 selectionOnly: Bool, nativeSelection: Bool, word: () -> NSRange?) {
        func inside(_ range: NSRange) -> Bool { range.length > 0 && LoomShownTextSelection.holds(range, length: string.length) }
        let plan = loom_text_menu_plan(kind == .anywhere, selected?.location ?? -1, selected?.length ?? 0, string.length, hasLink, linkHeader != nil, selectionOnly, nativeSelection)
        guard plan.source != 0 else { return nil }
        range = plan.source == 1 ? selected : plan.source == 2 ? linkRange : word().flatMap { inside($0) ? $0 : nil }
        let copied = range.flatMap { LoomShownTextSelection.copy(in: string, utf16: $0) }
        if range != nil, copied == nil { return nil }
        text = copied ?? linkHeader ?? (plan.all ? string as String : "")
        linkText = linkRange.flatMap { LoomShownTextSelection.copy(in: string, utf16: $0) } ?? linkHeader
        attributedRange = range ?? (plan.attributed ? NSRange(location: 0, length: string.length) : nil)
    }
}
