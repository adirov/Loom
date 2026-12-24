#if LOOM_PORTABLE
import Foundation
import LoomCore

public extension LoomView {
    var isApplyingScroll: Bool { scrolling.isNotifying }
    var scrollAppliedWithinListWindow: Bool { false }
    func isAccessibilityElement() -> Bool { hostAccessibilityIsElement?() ?? !isAccessibilityHidden }
    func mountedMediaDocument(for scroll: Element) -> LoomHostView? {
        let host = scrollContentHost ?? LoomHostView(frame: .zero), place = rect(of: scroll)
        host.isEventLess = true
        host.frame = CGRect(x: place.minX - scroll.scrollOffset.x, y: place.minY - scroll.scrollOffset.y, width: place.width, height: place.height + scroll.maxScrollOffset)
        if host.superview !== self { addSubview(host) }
        scrollContentHost = host
        return host
    }

    func snapshot(id: String) -> LoomPixelImage? { element(id: id).flatMap { surface.picture(of: $0, scale: max(1, window?.backingScaleFactor ?? 1)) } }
    var preservesPointerFocus: ((CGPoint) -> Bool)? {
        get { surface.keepsFocus }
        set { surface.keepsFocus = newValue }
    }

    func setPointerCursor(_ name: ((CGPoint) -> String?)?) { surface.pointerCursor = name }
    static func keyName(_ event: LoomInputEvent) -> String? { LoomKeyNames.navigation(event.keyCode) }
    func isLifted(_ element: Element) -> Bool { surface.isLifted(element) }
    func renderedImage(ofElement id: String, scale: CGFloat) -> (image: LoomPixelImage, frame: CGRect)? {
        updateIfPending()
        guard let frame = element(id: id).map({ rect(of: $0) }), let image = renderedImage(of: frame, scale: scale) else { return nil }
        return (image, frame)
    }

    func textAction(at point: CGPoint) -> (id: String, payload: Value, frame: CGRect, cursor: String)? {
        surface.textAction(at: point).map { hit in (hit.id, hit.payload, hit.frame, hit.cursor) }
    }

    func bindLazyRowResources(to list: Element, prepare: @escaping (LoomLazyRowLifetime, Value) -> Void, retire: @escaping (LoomLazyRowLifetime) -> Void) -> Bool {
        trust == .app && runtime.bindLazyRowResources(to: list, prepare: prepare, retire: retire)
    }

    func autoscroll(_ element: Element, with event: LoomInputEvent) {
        let y = convert(event.locationInWindow, from: nil).y, frame = rect(of: element)
        let distance = y < frame.minY ? y - frame.minY : max(0, y - frame.maxY)
        if element.maxScrollOffset > 0, distance != 0 { scrollByUser(element, by: distance) }
    }

    func configureTable(from document: Document, margin: CGFloat? = nil, keep: CGFloat? = nil) {
        guard case .record? = document.meta["table"] else { return }
        if let duration = document.meta["structuralAnimation"]?.asFiniteDouble { structuralAnimation = duration }
        if let background = document.meta["background"]?.asString { backgroundToken = background }
        if let focus = document.meta["acceptsFocus"] { acceptsFocus = focus.isTruthy }
    }
}
#endif
