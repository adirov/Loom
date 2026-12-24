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

extension TextBox {
    func selectedSpans(_ range: NSRange) -> LoomRichText? {
        if let hostSpans { return hostSpans.rich.slice(range) }
        guard key.host == nil, !key.spans.isNull else { return nil }
        let rich = TextSystem.spanText(key.spans, markdown: key.markdown, boldInk: key.boldInk, linkWeight: key.linkWeight)
        guard rich.string.utf16.elementsEqual((string as String).utf16) else { return nil }
        return rich.slice(range)
    }

    func attributed(_ range: NSRange) -> NSAttributedString? {
        guard range.location != NSNotFound, range.length > 0, NSMaxRange(range) <= string.length else { return nil }
        let out = NSMutableAttributedString(string: string.substring(with: range))
        for line in lines { line.addAttributes(in: range, to: out) }
        for link in links {
            let lo = max(link.range.location, range.location), hi = min(NSMaxRange(link.range), NSMaxRange(range))
            guard lo < hi else { continue }
            out.addAttribute(.link, value: link.target, range: NSRange(location: lo - range.location, length: hi - lo))
        }
        return out
    }
}

extension LoomView {
    public var textMenu: LoomTextMenuPresenter? {
        get { textSelection.menu }
        set { textSelection.menu = newValue }
    }
    public var selectionOnlyTextMenu: ((Element) -> Bool)? {
        get { textSelection.menuNeedsSelection }
        set { textSelection.menuNeedsSelection = newValue }
    }
    public var originalTextForCopy: ((Element) -> NSAttributedString?)? {
        get { textSelection.originalText }
        set { textSelection.originalText = newValue }
    }
    public var copyText: LoomTextCopier? {
        get { textSelection.copyText }
        set { textSelection.copyText = newValue }
    }
    public var copyAttributedText: LoomAttributedTextCopier? {
        get { textSelection.copyAttributedText }
        set { textSelection.copyAttributedText = newValue }
    }

    func adoptTextActions(_ context: LoomUIContext?) {
        textMenu = context?.textMenu
        copyText = context?.copyText
        copyAttributedText = context?.copyAttributedText
    }

    func textMenuKind(_ e: Element) -> LoomTextMenuKind? {
        guard e.kind == .text, !e.style.hidden else { return nil }
        if e.style.onLink != nil { return .anywhere }
        if TextSystem.hasMarkup(e), let box = laidOutText(e), !box.links.isEmpty || box.quotes.contains(where: { $0.link != nil }) {
            var p = e.parent
            while let x = p {
                if x.style.onLink != nil { return .anywhere }
                p = x.parent
            }
        }
        return e.style.selectable ? .linksOrSelection : nil
    }

    func textMenuContent(_ e: Element, at p: CGPoint) -> (selection: LoomTextMenuSelection, link: String?, linkValue: Any?, attributed: NSAttributedString?, selectionOnly: Bool, spans: LoomRichText?)? {
        guard textSelectionPermitted, let kind = textMenuKind(e), let box = textBox(e) else { return nil }
        let local = textPoint(e, box, root: p)
        guard local.x >= 0, local.y >= 0, local.x <= box.size.width, local.y <= box.size.height else { return nil }
        let selectionOnly = selectionOnlyTextMenu?(e) == true
        let nativeSelection = usesNativeParagraphTextInteraction || selectionOnly
        if nativeSelection, e.style.disabled { return nil }
        let hit = box.linkHit(at: local)
        guard let selection = LoomTextMenuSelection(kind: kind, string: box.string, selected: textSelection.element === e ? textSelection.range : nil,
                                                    hasLink: hit != nil, linkRange: hit?.range, linkHeader: hit?.header,
                                                    selectionOnly: selectionOnly, nativeSelection: nativeSelection,
                                                    word: { box.wordRange(at: local, nativeParagraph: nativeSelection) }) else { return nil }
        if e.style.selectable, let range = selection.range, textSelection.element !== e || textSelection.range != range {
            setTextSelection(e, range)
        }
        let attributed = selection.attributedRange.flatMap { attributedText(in: $0, element: e, box: box) }
        return (selection, hit?.target, hit.map { linkValue($0.target, in: e) }, attributed, selectionOnly, selection.range.flatMap(box.selectedSpans))
    }

    func openTextMenu(_ e: Element, event: LoomPlatformEvent, at p: CGPoint) -> Bool {
        guard let present = textMenu, let content = textMenuContent(e, at: p) else { return false }
        let selection = content.selection
        menuEvent = event
        defer { menuEvent = nil }
        present(self, LoomTextMenu(event: event, text: selection.text, link: content.link, attributedText: content.attributed, linkValue: content.linkValue, linkText: selection.linkText,
                                   selectionRange: selection.range, selectionOnly: content.selectionOnly, spans: content.spans))
        return true
    }

    public func textLink(at point: CGPoint) -> (element: Element, target: String, frame: CGRect)? {
        guard usesNativeParagraphTextInteraction || pointerCensus.contains(.markupText),
              let (element, _) = hitTextInteraction(at: point, matching: { $0.kind == .text && !$0.style.disabled && TextSystem.hasMarkup($0) }),
              let box = textBox(element), !box.links.isEmpty || !box.quotes.isEmpty else { return nil }
        let local = textPoint(element, box, root: point)
        guard let link = box.linkHit(at: local) else { return nil }
        return (element, link.target, link.frame.offsetBy(dx: point.x - local.x, dy: point.y - local.y))
    }

    public func nativeParagraphLink(at point: CGPoint) -> (target: String, frame: CGRect)? {
        guard usesNativeParagraphTextInteraction, let hit = textLink(at: point) else { return nil }
        return (hit.target, hit.frame)
    }

    public func nativeParagraphWordRange(at point: CGPoint) -> NSRange? {
        guard textSelectionPermitted, usesNativeParagraphTextInteraction,
              let (element, _) = hit(runtime.root, point, { $0.kind == .text && !$0.style.disabled }),
              let box = textBox(element), box.key.host != nil else { return nil }
        return box.wordRange(at: textPoint(element, box, root: point), nativeParagraph: true)
    }

    func linkValue(_ target: String, in e: Element) -> Any {
        if let value = runtime.libraries?.linkValue?(target) { return value }
        return e.style.spans == .null ? LoomMarkdownLink(target: target) : target
    }

    func attributedText(in range: NSRange, element: Element, box: TextBox) -> NSAttributedString? {
        func part(of source: NSAttributedString) -> NSAttributedString? {
            guard range.location >= 0, range.location < source.length,
                  range.length > 0, range.length <= source.length - range.location else { return nil }
            return source.attributedSubstring(from: range)
        }
        if let source = originalTextForCopy?(element), source.string.utf16.elementsEqual((box.string as String).utf16) { return part(of: source) }
        if let source = nativeParagraphText, box.key.host != nil, box.string.isEqual(to: source.string) { return part(of: source.bridged) }
        return resolvingLinks(box.attributed(range), in: element)
    }

    func resolvingLinks(_ text: NSAttributedString?, in e: Element) -> NSAttributedString? {
        guard let text, runtime.libraries?.linkValue != nil || e.style.spans == .null else { return text }
        let out = NSMutableAttributedString(attributedString: text)
        text.enumerateAttribute(.link, in: NSRange(location: 0, length: text.length)) { value, range, _ in
            if let target = value as? String { out.addAttribute(.link, value: linkValue(target, in: e), range: range) }
        }
        return out
    }
}
