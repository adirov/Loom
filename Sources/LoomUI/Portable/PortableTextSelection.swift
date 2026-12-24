#if LOOM_PORTABLE
import Foundation
import LoomCore

public extension LoomView {
    var permitsTextSelection: (() -> Bool)? {
        get { surface.textRules.permits }
        set {
            surface.textRules.permits = newValue
            if !textSelectionPermitted { clearTextSelection() }
        }
    }

    var textSelectionColor: ((Element) -> LoomColor?)? {
        get { surface.textRules.color }
        set { surface.textRules.color = newValue }
    }

    var preservesTextSelectionOnThemeChange: Bool {
        get { true }
        set {}
    }

    internal var textSelectionPermitted: Bool { permitsTextSelection?() != false }

    var selectedTextRange: NSRange? {
        guard textSelectionPermitted, let range = surface.textSelection?.range, range.length > 0 else { return nil }
        return range
    }

    var selectedText: String? {
        guard let range = selectedTextRange, let text = surface.textSelection.flatMap({ surface.text(of: $0.element) }) else { return nil }
        return Range(range, in: text).map { String(text[$0]) }
    }

    func setTextSelection(_ element: Element?, _ range: NSRange) {
        guard let element, range.location != NSNotFound else {
            surface.textSelection = nil
            return
        }
        updateIfPending()
        guard textSelectionPermitted, let text = surface.text(of: element), LoomTextSelectionRules.holds(range, length: text.utf16.count) else { return }
        surface.textSelection = LoomSurfaceSelection(element, range)
    }

    func hasTextSelection(in element: Element) -> Bool { selectedTextRange != nil && surface.textSelection?.element === element }
    func clearTextSelection() { surface.textSelection = nil }
    func clearTextSelection(in element: Element) {
        if surface.textSelection?.element === element { clearTextSelection() }
    }

    func concealsSpoiler(at point: CGPoint) -> Bool { surface.text(at: point)?.isConcealed == true }
    func nativeParagraphLink(at point: CGPoint) -> (target: String, frame: CGRect)? { nativeParagraphText == nil ? nil : surface.text(at: point)?.link }
    func nativeParagraphWordRange(at point: CGPoint) -> NSRange? {
        guard textSelectionPermitted, nativeParagraphText != nil, let text = surface.text(at: point), !text.element.style.disabled else { return nil }
        return text.word
    }

    var holdsHostedTextSelection: Bool { textSelectionPermitted && window?.focusTarget === self && hostedTextSelection?.hasSelection() == true }

    func takesCopy(_ text: String, ofSelection: Bool) -> Bool { ofSelection ? copySelectedText() : takesCopy(text, NSAttributedString(string: text)) }

    func keepsTextSelection(in selected: Element, pressing element: Element) -> Bool { preservesTextSelectionOnPress?(selected, element) == true }

    func pressed(onText: Bool, extending: Bool) {
        if extending, nativeParagraphText != nil { return }
        if onText {
            if let editor = window?.focusedTextInput, editor !== self { return }
            window?.makeFirstResponder(self)
        } else if nativeParagraphText != nil { window?.makeFirstResponder(nil) }
    }

    func openTextMenu(_ text: LoomSurfaceText, anywhere: Bool) -> Bool? {
        guard textMenu != nil, let event = menuEvent ?? activationEvent, let copied = copied(text.element) else { return nil }
        return openTextMenu(text.element, anywhere ? .anywhere : .linksOrSelection, copied, link: text.link.map { ($0.target, text.linkRange, text.linkHeader) }, event: event) { _ in
            copied.string.substring(with: text.word).allSatisfy(\.isWhitespace) ? nil : text.word
        }
    }
}

extension LoomView {
    var selectedPart: (element: Element, range: NSRange, text: LoomCopiedText)? {
        guard let range = selectedTextRange, let element = surface.textSelection?.element, let text = copied(element), NSMaxRange(range) <= text.string.length else { return nil }
        return (element, range, text)
    }

    func adoptContextTextActions() {
        adoptTextActions(context)
        surface.textRules.copies = nil
    }

    private func copied(_ e: Element) -> LoomCopiedText? {
        guard let text = surface.text(of: e) else { return nil }
        let string = NSString(string: text), host = hostText(e.style.spans)?.layout
        return LoomCopiedText(string: string, isHosted: host != nil, attributed: { range in
            guard range.location >= 0, range.length > 0, NSMaxRange(range) <= string.length else { return nil }
            let out = NSMutableAttributedString(string: string.substring(with: range))
            for style in self.surface.textStyles(of: e) {
                let shared = NSIntersectionRange(style.range, range)
                if shared.length > 0 { out.addAttributes(style.attributes, range: NSRange(location: shared.location - range.location, length: shared.length)) }
            }
            return out
        }, spans: { range in
            if let host { return host.sourceSpans?.rich.slice(range) }
            return TextSystem.key(text: text, like: e).selectedSpans(range, of: string)
        })
    }
}
#endif
