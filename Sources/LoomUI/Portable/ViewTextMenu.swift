import CLoomBridge
import Foundation
import LoomCore

public struct LoomMarkdownLink: Hashable {
    public let target: String
}

public typealias LoomTextMenuPresenter = (LoomView, LoomTextMenu) -> Void

public struct LoomTextMenu {
    public let event: LoomPlatformEvent, text: String, link: String?, attributedText: NSAttributedString?
    public let linkValue: Any?, linkText: String?, selectionRange: NSRange?, selectionOnly: Bool, spans: LoomRichText?

    public init(event: LoomPlatformEvent, text: String, link: String?, attributedText: NSAttributedString? = nil, linkValue: Any? = nil, linkText: String? = nil, selectionRange: NSRange? = nil, selectionOnly: Bool = false, spans: LoomRichText? = nil) {
        (self.event, self.text, self.link, self.attributedText) = (event, text, link, attributedText)
        (self.linkValue, self.linkText) = (linkValue ?? link, linkText ?? link)
        (self.selectionRange, self.selectionOnly, self.spans) = (selectionRange, selectionOnly, spans)
    }
}

public extension LoomUIContext {
    var textMenu: LoomTextMenuPresenter? {
        get { platform.textMenu } set { platform.textMenu = newValue }
    }
}

struct LoomCopiedText {
    let string: NSString, isHosted: Bool
    let attributed: (NSRange) -> NSAttributedString?
    let spans: (NSRange) -> LoomRichText?
}

extension TextKey {
    func selectedSpans(_ range: NSRange, of string: NSString) -> LoomRichText? {
        guard loom_selection_spans(host != nil, spans.isNull) else { return nil }
        let rich = TextSystem.spanText(spans, markdown: markdown, boldInk: boldInk, linkWeight: linkWeight)
        guard loom_selection_matches(Array(rich.string.utf8), rich.string.utf8.count, Array((string as String).utf8), (string as String).utf8.count) else { return nil }
        return rich.slice(range)
    }
}

extension LoomView {
    public var selectedTextRange: NSRange? {
        guard let range = activeTextSelection?.range, loom_selection_selected(textSelectionPermitted, range.length, true) else { return nil }
        return range
    }

    public var selectedText: String? { selectedPart.flatMap { LoomShownTextSelection.copy(in: $0.text.string, utf16: $0.range) } }
    public var selectedSpans: LoomRichText? { selectedPart.flatMap { $0.text.spans($0.range) } }
    public var selectedAttributedText: NSAttributedString? { selectedPart.flatMap { attributedText(in: $0.range, of: $0.element, $0.text) } }
    public func hasTextSelection(in element: Element) -> Bool {
        loom_selection_selected(textSelectionPermitted, activeTextSelection?.range.length ?? 0, activeTextSelection?.element === element)
    }

    func adoptTextActions(_ context: LoomUIContext?) {
        (textMenu, copyText, copyAttributedText) = (context?.textMenu, context?.copyText, context?.copyAttributedText)
    }

    func copySelectedText() -> Bool {
        let action = loom_selection_copy(textSelectionPermitted, hostedTextSelection != nil)
        guard action != 0 else { return false }
        if let hostedTextSelection, action == 1 { hostedTextSelection.copy(); return true }
        guard let text = selectedText else { return false }; return takesCopy(text, selectedAttributedText)
    }

    func takesCopy(_ text: String, _ attributed: @autoclosure () -> NSAttributedString?) -> Bool {
        let job = loom_selection_copier(0, copyAttributedText != nil, copyText != nil)
        if job == 1, let copier = copyAttributedText, let attributed = attributed(), copier(attributed) { return true }
        if job == 0 || (job == 1 && loom_selection_copier(1, false, copyText != nil) != 2) { return false }
        return copyText?(text) == true
    }

    func openTextMenu(_ e: Element, _ kind: LoomTextMenuKind, _ text: LoomCopiedText, link: (target: String, range: NSRange?, header: String?)?, event: LoomPlatformEvent,
                      word: (_ nativeSelection: Bool) -> NSRange?) -> Bool {
        guard let present = textMenu, textSelectionPermitted else { return false }
        let selectionOnly = selectionOnlyTextMenu?(e) == true
        let mode = loom_text_menu_present(nativeParagraphText != nil, selectionOnly, e.style.disabled)
        guard mode != 0 else { return false }
        let nativeSelection = mode == 2
        let selected = hasTextSelection(in: e) ? selectedTextRange : nil
        guard let selection = LoomTextMenuSelection(kind: kind, string: text.string, selected: selected, hasLink: link != nil, linkRange: link?.range, linkHeader: link?.header,
                                                    selectionOnly: selectionOnly, nativeSelection: nativeSelection, word: { word(nativeSelection) }) else { return false }
        if let range = selection.range, loom_text_menu_select(e.style.selectable, selected == range) { setTextSelection(e, range) }
        let attributed = selection.attributedRange.flatMap { attributedText(in: $0, of: e, text) }
        menuEvent = event; defer { menuEvent = nil }
        present(self, LoomTextMenu(event: event, text: selection.text, link: link?.target, attributedText: attributed, linkValue: link.map { linkValue($0.target, in: e) },
                                   linkText: selection.linkText, selectionRange: selection.range, selectionOnly: selectionOnly, spans: selection.range.flatMap(text.spans)))
        return true
    }

    private func linkValue(_ target: String, in e: Element) -> Any {
        if let value = runtime.libraries?.linkValue?(target) { return value }
        return loom_selection_links(false, e.style.spans == .null) == 2 ? LoomMarkdownLink(target: target) : target
    }

    private func attributedText(in range: NSRange, of e: Element, _ text: LoomCopiedText) -> NSAttributedString? {
        func part(of source: NSAttributedString) -> NSAttributedString? {
            guard loom_selection_attributed(range.location, range.length, source.length) else { return nil }
            return source.attributedSubstring(from: range)
        }
        let original = originalTextForCopy?(e), shown = text.string as String
        let same = original.map { loom_selection_matches(Array($0.string.utf8), $0.string.utf8.count, Array(shown.utf8), shown.utf8.count) } ?? false
        let choice = loom_selection_source(text.isHosted, nativeParagraphText != nil, original != nil, same)
        if let original, choice == 1 { return part(of: original) }
        if let source = nativeParagraphText, choice == 2, text.string.isEqual(to: source.string) { return part(of: source.bridged) }
        return resolvingLinks(text.attributed(range), in: e)
    }

    private func resolvingLinks(_ text: NSAttributedString?, in e: Element) -> NSAttributedString? {
        guard let text, loom_selection_links(runtime.libraries?.linkValue != nil, e.style.spans == .null) != 0 else { return text }
        let out = NSMutableAttributedString(attributedString: text)
        text.enumerateAttribute(.link, in: NSRange(location: 0, length: text.length)) { value, range, _ in
            guard let target = value as? String else { return }
            let value = linkValue(target, in: e)
            #if canImport(CoreText)
            out.addAttribute(.link, value: value, range: range)
            #else
            if value is LoomAttributeValue || value is String { out.addAttribute(.link, value: value, range: range) }
            #endif
        }
        return out
    }
}
