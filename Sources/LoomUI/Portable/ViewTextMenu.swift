import Foundation
import LoomCore

public struct LoomMarkdownLink: Hashable {
    public let target: String
}

public typealias LoomTextMenuPresenter = (LoomView, LoomTextMenu) -> Void

public struct LoomTextMenu {
    public let event: LoomPlatformEvent
    public let text: String
    public let link: String?
    public let attributedText: NSAttributedString?
    public let linkValue: Any?
    public let linkText: String?
    public let selectionRange: NSRange?
    public let selectionOnly: Bool
    public let spans: LoomRichText?

    public init(event: LoomPlatformEvent, text: String, link: String?, attributedText: NSAttributedString? = nil, linkValue: Any? = nil, linkText: String? = nil, selectionRange: NSRange? = nil, selectionOnly: Bool = false, spans: LoomRichText? = nil) {
        self.event = event
        self.text = text
        self.link = link
        self.attributedText = attributedText
        self.linkValue = linkValue ?? link
        self.linkText = linkText ?? link
        self.selectionRange = selectionRange
        self.selectionOnly = selectionOnly
        self.spans = spans
    }
}

public extension LoomUIContext {
    var textMenu: LoomTextMenuPresenter? {
        get { platform.textMenu }
        set { platform.textMenu = newValue }
    }
}

struct LoomCopiedText {
    let string: NSString
    let isHosted: Bool
    let attributed: (NSRange) -> NSAttributedString?
    let spans: (NSRange) -> LoomRichText?
}

extension TextKey {
    func selectedSpans(_ range: NSRange, of string: NSString) -> LoomRichText? {
        guard host == nil, !spans.isNull else { return nil }
        let rich = TextSystem.spanText(spans, markdown: markdown, boldInk: boldInk, linkWeight: linkWeight)
        guard rich.string.utf16.elementsEqual((string as String).utf16) else { return nil }
        return rich.slice(range)
    }
}

extension LoomView {
    public var selectedAttributedText: NSAttributedString? { selectedPart.flatMap { attributedText(in: $0.range, of: $0.element, $0.text) } }

    func adoptTextActions(_ context: LoomUIContext?) {
        textMenu = context?.textMenu
        copyText = context?.copyText
        copyAttributedText = context?.copyAttributedText
    }

    func copySelectedText() -> Bool {
        guard textSelectionPermitted else { return false }
        if let hostedTextSelection {
            hostedTextSelection.copy()
            return true
        }
        guard let text = selectedText else { return false }
        return takesCopy(text, selectedAttributedText)
    }

    func takesCopy(_ text: String, _ attributed: @autoclosure () -> NSAttributedString?) -> Bool {
        if let copier = copyAttributedText, let attributed = attributed(), copier(attributed) { return true }
        return copyText?(text) == true
    }

    func openTextMenu(_ e: Element, _ kind: LoomTextMenuKind, _ text: LoomCopiedText, link: (target: String, range: NSRange?, header: String?)?, event: LoomPlatformEvent,
                      word: (_ nativeSelection: Bool) -> NSRange?) -> Bool {
        guard let present = textMenu, textSelectionPermitted else { return false }
        let selectionOnly = selectionOnlyTextMenu?(e) == true
        let nativeSelection = nativeParagraphText != nil || selectionOnly
        if nativeSelection, e.style.disabled { return false }
        let selected = hasTextSelection(in: e) ? selectedTextRange : nil
        guard let selection = LoomTextMenuSelection(kind: kind, string: text.string, selected: selected, hasLink: link != nil, linkRange: link?.range, linkHeader: link?.header,
                                                    selectionOnly: selectionOnly, nativeSelection: nativeSelection, word: { word(nativeSelection) }) else { return false }
        if e.style.selectable, let range = selection.range, selected != range { setTextSelection(e, range) }
        let attributed = selection.attributedRange.flatMap { attributedText(in: $0, of: e, text) }
        menuEvent = event
        defer { menuEvent = nil }
        present(self, LoomTextMenu(event: event, text: selection.text, link: link?.target, attributedText: attributed, linkValue: link.map { linkValue($0.target, in: e) },
                                   linkText: selection.linkText, selectionRange: selection.range, selectionOnly: selectionOnly, spans: selection.range.flatMap(text.spans)))
        return true
    }

    private func linkValue(_ target: String, in e: Element) -> Any {
        if let value = runtime.libraries?.linkValue?(target) { return value }
        return e.style.spans == .null ? LoomMarkdownLink(target: target) : target
    }

    private func attributedText(in range: NSRange, of e: Element, _ text: LoomCopiedText) -> NSAttributedString? {
        func part(of source: NSAttributedString) -> NSAttributedString? {
            guard range.location >= 0, range.location < source.length,
                  range.length > 0, range.length <= source.length - range.location else { return nil }
            return source.attributedSubstring(from: range)
        }
        if let source = originalTextForCopy?(e), source.string.utf16.elementsEqual((text.string as String).utf16) { return part(of: source) }
        if let source = nativeParagraphText, text.isHosted, text.string.isEqual(to: source.string) { return part(of: source.bridged) }
        return resolvingLinks(text.attributed(range), in: e)
    }

    private func resolvingLinks(_ text: NSAttributedString?, in e: Element) -> NSAttributedString? {
        guard let text, runtime.libraries?.linkValue != nil || e.style.spans == .null else { return text }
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
