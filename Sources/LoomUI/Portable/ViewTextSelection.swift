import Foundation
import LoomCore

struct LoomTextPress {
    let point: CGPoint
    let location: CGPoint
    let clicks: Int
    let extends: Bool

    init(point: CGPoint, location: CGPoint, clicks: Int, extends: Bool) {
        (self.point, self.location, self.clicks, self.extends) = (point, location, clicks, extends)
    }

    init(_ event: LoomInputEvent, at point: CGPoint) {
        self.init(point: point, location: event.locationInWindow, clicks: event.clickCount, extends: event.eventModifiers.contains(.shift))
    }
}

final class LoomTextSelection {
    weak var element: Element?
    var range = LoomTextSelectionRules.none
    var string: NSString = ""
    weak var anchorElement: Element?
    var anchor: CGPoint?
    var downLocation: CGPoint?
    weak var observedWindow: LoomHostWindow?
    var hosted: LoomHostedTextSelection?
    var color: ((Element) -> LoomColor?)?
    var permits: (() -> Bool)?
    var survivesPress: ((Element, Element) -> Bool)?
    var survivesThemeChange = false
    var nativeParagraph: LoomCoreTextBackend.Label?
    var menu: LoomTextMenuPresenter?
    var menuNeedsSelection: ((Element) -> Bool)?
    var originalText: ((Element) -> NSAttributedString?)?
    var copyText: LoomTextCopier?
    var copyAttributedText: LoomAttributedTextCopier?

    var hasSelection: Bool { element != nil && range.location != NSNotFound }
}

extension LoomView {
    public var hostedTextSelection: LoomHostedTextSelection? {
        get { textSelection.hosted }
        set { textSelection.hosted = newValue }
    }
    public var textSelectionColor: ((Element) -> LoomColor?)? {
        get { textSelection.color }
        set { textSelection.color = newValue }
    }
    public var permitsTextSelection: (() -> Bool)? {
        get { textSelection.permits }
        set {
            textSelection.permits = newValue
            if !textSelectionPermitted { clearTextSelection() }
        }
    }
    public var preservesTextSelectionOnPress: ((Element, Element) -> Bool)? {
        get { textSelection.survivesPress }
        set { textSelection.survivesPress = newValue }
    }
    public var preservesTextSelectionOnThemeChange: Bool {
        get { textSelection.survivesThemeChange }
        set { textSelection.survivesThemeChange = newValue }
    }
    public var nativeParagraphText: LoomCoreTextBackend.Label? {
        get { textSelection.nativeParagraph }
        set { textSelection.nativeParagraph = newValue }
    }
    var textSelectionPermitted: Bool { textSelection.permits?() != false }
    var usesNativeParagraphTextInteraction: Bool { textSelection.nativeParagraph != nil }

    func textBox(_ e: Element) -> TextBox? {
        guard e.kind == .text, !e.style.hidden else { return nil }
        return laidOutText(e)
    }

    func textPoint(_ e: Element, _ box: TextBox, root p: CGPoint) -> CGPoint {
        let local = drawnPoint(p, in: e) ?? CGPoint(x: -CGFloat.greatestFiniteMagnitude, y: -CGFloat.greatestFiniteMagnitude)
        let origin = LoomTextSelectionRules.origin(of: box.size, in: e)
        return CGPoint(x: local.x - origin.x, y: local.y - origin.y)
    }

    func selectableText(at p: CGPoint) -> (Element, TextBox, CGPoint)? {
        guard let (e, _) = hitTextInteraction(at: p, matching: { $0.kind == .text && $0.style.selectable }), let box = textBox(e) else { return nil }
        let local = textPoint(e, box, root: p)
        guard local.x >= 0, local.y >= 0, local.x <= box.size.width, local.y <= box.size.height else { return nil }
        return (e, box, local)
    }

    public var selectedTextRange: NSRange? {
        guard textSelectionPermitted, textSelection.hasSelection, textSelection.range.length > 0 else { return nil }
        return textSelection.range
    }

    public var selectedText: String? {
        guard let range = selectedTextRange, let element = textSelection.element, let box = textBox(element),
              range.upperBound <= box.string.length else { return nil }
        return box.string.substring(with: range)
    }

    public var selectedSpans: LoomRichText? {
        guard let range = selectedTextRange, let element = textSelection.element, let box = textBox(element) else { return nil }
        return box.selectedSpans(range)
    }

    public var selectedAttributedText: NSAttributedString? {
        guard textSelectionPermitted, textSelection.hasSelection, let e = textSelection.element, let box = textBox(e) else { return nil }
        let r = textSelection.range
        guard r.location + r.length <= box.string.length, r.length > 0 else { return nil }
        return attributedText(in: r, element: e, box: box)
    }

    func selectionColor(for element: Element) -> LoomColor {
        let fallback = Self.systemSelectionColors
        if window?.isKeyWindow == false { return fallback.inactive }
        return textSelectionColor?(element) ?? theme.colorOrNil(.token("selection")) ?? theme.color(.token("accent"), default: "accent").copy(alpha: 0.3) ?? fallback.active
    }

    public func setTextSelection(_ e: Element?, _ range: NSRange) {
        guard e == nil || textSelectionPermitted else { return }
        if let e, range.location != NSNotFound {
            guard let box = textBox(e), LoomTextSelectionRules.holds(range, length: box.string.length) else { return }
        }
        let previous = textSelection.element
        textSelection.element = range.location == NSNotFound ? nil : e
        textSelection.range = textSelection.element == nil ? LoomTextSelectionRules.none : range
        textSelection.string = textSelection.element.flatMap { textBox($0)?.string } ?? ""
        showTextSelection(insteadOf: previous)
    }

    func dropStaleTextSelection() {
        guard let box = textSelection.element.flatMap(laidOutText), !box.string.isEqual(textSelection.string) else { return }
        setTextSelection(nil, LoomTextSelectionRules.none)
    }

    func preservesSelection(on target: Element) -> Bool {
        guard let preserve = preservesTextSelectionOnPress, let element = textSelection.element,
              hasTextSelection(in: element) else { return false }
        return preserve(element, target)
    }

    public func hasTextSelection(in element: Element) -> Bool {
        textSelectionPermitted && textSelection.element === element && textSelection.hasSelection && textSelection.range.length > 0
    }

    public func clearTextSelection(in element: Element) {
        guard textSelection.element === element || textSelection.anchorElement === element else { return }
        clearTextSelection()
    }

    public func clearTextSelection() {
        textSelection.anchor = nil
        textSelection.anchorElement = nil
        guard textSelection.element != nil else { return }
        setTextSelection(nil, LoomTextSelectionRules.none)
    }

    func pressText(_ press: LoomTextPress, reachesText: Bool = true, control: () -> Element?) -> Bool {
        let keepsSelection = preservesTextSelectionOnPress != nil && textSelection.hasSelection && control().map(preservesSelection) == true
        let onText = !keepsSelection && selectText(press, reachesText)
        if usesNativeParagraphTextInteraction, !onText, !press.extends { window?.makeFirstResponder(nil) }
        return onText
    }

    private func selectText(_ press: LoomTextPress, _ reachesText: Bool) -> Bool {
        guard textSelectionPermitted else {
            clearTextSelection()
            return false
        }
        if !press.extends { clearTextSelection() }
        guard reachesText, let (e, box, local) = selectableText(at: press.point),
              !usesNativeParagraphTextInteraction || !e.style.disabled else { return false }
        let line = box.findIndex(local)
        guard line != -1, !box.isOutsideText(local, line: line, nativeParagraph: usesNativeParagraphTextInteraction) else { return false }
        if !usesNativeParagraphTextInteraction || !press.extends { window?.makeFirstResponder(self) }
        if press.extends { return true }
        textSelection.anchorElement = e
        textSelection.anchor = local
        textSelection.downLocation = press.location
        return true
    }

    func dragText(_ press: LoomTextPress) -> Bool {
        guard textSelectionPermitted else {
            clearTextSelection()
            return false
        }
        guard let e = textSelection.anchorElement, let anchor = textSelection.anchor, let box = textBox(e) else { return false }
        if let down = textSelection.downLocation {
            if LoomTextSelectionRules.isStillPressed(from: down, to: press.location) { return true }
            textSelection.downLocation = nil
        }
        let current = textPoint(e, box, root: press.point)
        if press.clicks == 2, e.style.selectWhole {
            setTextSelection(e, NSRange(location: 0, length: box.string.length))
            return true
        }
        setTextSelection(e, box.selectedRange(start: anchor, current: current, byWord: press.clicks == 2))
        return true
    }

    func releaseText(_ press: LoomTextPress) -> Bool {
        guard textSelectionPermitted else {
            clearTextSelection()
            return false
        }
        let p = press.point
        let anchored = textSelection.anchorElement
        let pressed = textSelection.anchor
        textSelection.anchor = nil
        textSelection.anchorElement = nil
        textSelection.downLocation = nil
        if press.clicks >= 2,
           let e = anchored ?? (usesNativeParagraphTextInteraction ? selectableText(at: p)?.0 : nil),
           let box = textBox(e) {
            let local = textPoint(e, box, root: p)
            if press.clicks == 2, let pressed, textSelection.element === e, textSelection.range.length > 0,
               box.wordRange(at: pressed, nativeParagraph: usesNativeParagraphTextInteraction) != box.wordRange(at: local, nativeParagraph: usesNativeParagraphTextInteraction) {
                return true
            }
            let range = press.clicks == 3 ? box.paragraphRange(at: local, nativeParagraph: usesNativeParagraphTextInteraction) :
                (e.style.selectWhole ? NSRange(location: 0, length: box.string.length) : box.wordRange(at: local, nativeParagraph: usesNativeParagraphTextInteraction))
            if let range = range { setTextSelection(e, range) }
            return true
        }
        if press.clicks == 1, press.extends, textSelection.hasSelection, let e = textSelection.element, let box = textBox(e) {
            if anchored == nil, isTextInteractionOccluded(at: p, matching: { $0 === e }) {
                return false
            }
            let index = box.findCharacterIndex(textPoint(e, box, root: p), nativeParagraph: usesNativeParagraphTextInteraction, allowsEnd: true)
            setTextSelection(e, LoomTextSelectionRules.extended(textSelection.range, to: index))
            return true
        }
        return textSelection.hasSelection || anchored != nil
    }

    func copySelectedText() -> Bool {
        guard textSelectionPermitted else { return true }
        if let hostedTextSelection {
            hostedTextSelection.copy()
            return true
        }
        guard let text = selectedText else { return true }
        if let copier = copyAttributedText, let attributed = selectedAttributedText, copier(attributed) { return true }
        return copyText?(text) == true
    }
}
