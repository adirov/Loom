#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

public protocol LoomTextSurface: AnyObject {
    var session: LoomLayoutSession { get }
    func text(of element: Element) -> LoomSurfaceText?
    func element(at point: CGPoint, where match: (Element) -> Bool) -> Element?
    func point(_ point: CGPoint, in element: Element) -> CGPoint?
    func concealsText(at point: CGPoint) -> Bool?
}

public extension LoomTextSurface {
    private var stillDocument: LoomHostedDocument<LoomStillPoses> { LoomHostedDocument(runtime: session.runtime) { element, _ in !element.style.hidden } }

    func text(of element: Element) -> LoomSurfaceText? { nil }
    func element(at point: CGPoint, where match: (Element) -> Bool) -> Element? { stillDocument.hit(point, where: match)?.element }
    func point(_ point: CGPoint, in element: Element) -> CGPoint? {
        let origin = stillDocument.frame(of: element).origin
        return CGPoint(x: point.x - origin.x, y: point.y - origin.y)
    }
    func concealsText(at point: CGPoint) -> Bool? { nil }
}

public struct LoomSurfaceText {
    public typealias Header = (text: String, target: String, frame: CGRect)

    let layout: LoomHostTextLayout
    let headers: [Header]

    public init(_ layout: LoomHostTextLayout, headers: [Header] = []) { (self.layout, self.headers) = (layout, headers) }

    public static func origin(of size: CGSize, in element: Element) -> CGPoint { LoomTextSelectionRules.origin(of: size, in: element) }

    func box(for element: Element) -> TextBox {
        let box = TextBox(key: TextSystem.key(text: layout.string as String, like: element), layout: layout)
        box.quotes = headers.map { header in
            TextQuote(frame: header.frame, color: .clear, header: LoomCoreTextBackend.line(header.text), headerText: header.text, link: header.target)
        }
        return box
    }
}

public struct LoomShownTextSelection {
    public let element: Element
    public let string: NSString
    public let range: NSRange
    public let rects: [CGRect]
    public let isRectangular: Bool
    public let color: LoomColor
}

extension LoomView: LoomTextHitHost {
    static var systemSelectionColors: (active: LoomColor, inactive: LoomColor) {
        let gray = LoomColor(red: 2.0 / 3, green: 2.0 / 3, blue: 2.0 / 3, alpha: 1)
        return (gray, gray)
    }

    var pointerCensus: PointerCensus { runtime.pointerCensus }

    func hit(_ e: Element, _ p: CGPoint, _ match: (Element) -> Bool) -> (Element, CGPoint)? {
        surface.element(at: p, where: match).map { ($0, drawnPoint(p, in: $0) ?? .zero) }
    }

    func activeTextInteractionOccluder() -> String? {
        guard trust == .app, let id = runtime.document.meta["textInteractionOccluder"]?.asString, !id.isEmpty else { return nil }
        return id
    }

    func drawnPoint(_ p: CGPoint, in e: Element) -> CGPoint? { surface.point(p, in: e) }

    func laidOutText(_ e: Element) -> TextBox? {
        guard let host = hostText(e.style.spans) else { return surface.text(of: e)?.box(for: e) }
        var key = TextSystem.key(text: "", like: e)
        key.host = HostTextIdentity(id: host.id, generation: host.generation, paletteIdentity: host.layout.paletteIdentity, filterID: nil, smooth: e.style.smoothFonts, font: e.effectiveFont)
        return TextBox(key: key, layout: host.layout)
    }

    func showTextSelection(insteadOf previous: Element?) { LoomHostMotion.requestFrame() }

    func dropLostTextSelection() {
        guard let element = textSelection.element else { return }
        var top = element
        while let parent = top.parent { top = parent }
        if top === runtime.root { dropStaleTextSelection() } else { clearTextSelection() }
    }

    func leaveTextSelection() {
        hostedTextSelection?.clear()
        clearTextSelection()
    }
}

public extension LoomView {
    private func press(_ point: CGPoint, _ clicks: Int, _ extends: Bool) -> LoomTextPress {
        LoomTextPress(point: point, location: convert(point, to: nil), clicks: clicks, extends: extends)
    }

    func pressText(at point: CGPoint, clicks: Int, extending: Bool, reachesText: Bool, control: () -> Element?) -> Bool {
        pressText(press(point, clicks, extending), reachesText: reachesText, control: control)
    }

    func dragText(to point: CGPoint, clicks: Int) -> Bool { dragText(press(point, clicks, false)) && textSelection.hasSelection }

    func releaseText(at point: CGPoint, clicks: Int, extending: Bool, over pressed: Element?) -> Bool {
        pressed.map(preservesSelection) != true && releaseText(press(point, clicks, extending))
    }

    func selectsText(at point: CGPoint) -> Bool { pointerCensus.contains(.selectableText) && selectableText(at: point) != nil }

    var shownTextSelection: LoomShownTextSelection? {
        guard let range = selectedTextRange, let element = textSelection.element, let box = textBox(element), NSMaxRange(range) <= box.string.length else { return nil }
        return LoomShownTextSelection(element: element, string: box.string, range: range, rects: box.selectionRects(range),
                                      isRectangular: box.usesRectangularSelection, color: selectionColor(for: element))
    }

    func concealsSpoiler(at point: CGPoint) -> Bool {
        if let conceals = surface.concealsText(at: point) { return conceals }
        guard pointerCensus.contains(.markupText),
              let (element, _) = hitTextInteraction(at: point, matching: { $0.kind == .text && !$0.style.disabled && TextSystem.hasMarkup($0) }),
              let box = textBox(element), !box.spoilers.isEmpty else { return false }
        return box.spoiler(at: textPoint(element, box, root: point))
    }

    var offersTextCopy: Bool { textSelectionPermitted && (hostedTextSelection != nil ? window?.focusTarget === self : selectedText != nil) }

    func copyTextSelection(orElse write: (String) -> Void) -> Bool {
        guard offersTextCopy else { return false }
        if !copySelectedText(), let text = selectedText { write(text) }
        return true
    }

    func offersTextMenu(_ element: Element) -> Bool { textMenuKind(element) != nil && textSelectionPermitted }

    func openTextMenu(_ element: Element, at point: CGPoint) -> Bool {
        guard let event = menuEvent ?? activationEvent else { return false }
        return openTextMenu(element, event: event, at: point)
    }

    func textMenuCopy(_ element: Element, at point: CGPoint) -> (text: String, isLink: Bool)? {
        textMenuContent(element, at: point).map { ($0.link ?? $0.selection.text, $0.link != nil) }
    }
}
#endif
