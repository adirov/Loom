#if LOOM_PORTABLE
import CLoomBridge
import Foundation
import LoomCore
import LoomNavigation

public extension LoomModalMorph {
    static func displayedBounds(_ host: LoomHost) -> CGRect { host.bounds }

    static func controlImage(_ host: LoomHost, rect: CGRect? = nil, scale: CGFloat? = nil) -> LoomPixelImage? {
        guard let view = host.hostView, view.window != nil, case let shown = rect ?? view.bounds, ModalMorphCapture.hasArea(shown.size) else { return nil }
        return view.picture(in: shown, scale: scale)
    }

    static func controlShape(_ host: LoomHost, coverageRatio: CGFloat = 0.7) -> (radius: CGFloat, corners: LoomPlatformCorners) {
        guard let view = host.hostView else { return (0, .all) }
        return LoomModalMorphGeometry.controlShape(root: view, allCorners: .all, boundsSize: { $0.bounds.size }, overrideRadius: { _ in nil }, providedShape: {
            if let shape = $0 as? LoomMorphCornerProviding { return (shape.morphCornerRadius, shape.morphCorners) }
            return $0.cornerRadius > 0 ? ($0.cornerRadius, $0.maskedCorners) : nil
        }, layerCornerRadius: { ($0 as? LoomLayerView)?.hosted.cornerRadius ?? 0 }, children: { $0.subviews })
    }
}

public extension LoomView {
    static func releaseActivePointerLock() { releasePointerLocks() }

    func reload(context: LoomUIContext, document: Document, bindLazyRowResources: ((LoomView) -> Void)? = nil) {
        guard runtime.document != document else {
            return update(context: context, document: document, bindLazyRowResources: bindLazyRowResources)
        }
        let field = focusedFieldId, selection = field == nil ? nil : surface.fieldSelection
        for scroll in scrolling.moves.compactMap(\.scroll) { scroll.scrollOffset.y = restingScrollOffset(of: scroll) }
        let state = LoomReloadState(runtime)
        if field != nil { fieldFocused(nil) }
        update(context: context, document: document, bindLazyRowResources: bindLazyRowResources)
        updateIfPending()
        state.hold(in: self, updateImmediately: true)
        state.restore(in: self)
        if let field, focusField(id: field) { surface.fieldSelection = selection }
    }

    static func keyModifiers(_ flags: LoomModifierFlags) -> Value { flags.names }

    @discardableResult
    func paste(_ text: String) -> Bool {
        guard runtime.document.handlers.contains(where: { $0.name == "paste" }), let id = focusedFieldId else { return false }
        return handleTaking("paste", [.string(id), .string(element(id: id)?.style.secretField.isEmpty == false ? "" : text)])
    }

    func announceLayoutChange(focusingFirst: Bool = false) { postLayoutChange() }
    func adoptBacking(of window: LoomViewWindow?) {}

    func mouseMoved(with event: LoomInputEvent) {
        _ = surfaceTakes(event)
        pointerMoved(to: convert(event.locationInWindow, from: nil))
    }

    func mouseExited(with event: LoomInputEvent) {
        _ = surfaceTakes(event)
        pointerMoved(to: nil)
    }

    func preferLayerBackedListRendering() {}

    @discardableResult
    func reveal(id: String, animated: Bool = true, flash: Bool = true) -> Bool {
        cancelPendingMinimalReveal()
        surface.wakeForReading()
        updateNow()
        let scale = window?.backingScaleFactor ?? LoomRevealRuntimePlan.defaultRasterScale
        if surface.revealRow(id, scale: scale, animated: animated && showsGlides, flash: flash) {
            LoomHostMotion.requestFrame(in: window)
            return true
        }
        #if LOOM_NO_SWIFT_ENGINE
        return false
        #else
        return keepingRows { row in
            guard let shown = row(id), !shown.style.hidden else { return false }
            let near = LoomRevealFlashGeometry.scrollAncestor(shown).flatMap { scroll in
                glide(to: shown, id: id, in: scroll, animated: animated) { row, scroll in
                    let frame = LoomRevealFlashGeometry.revealRowFrame(row, absoluteFrame: LoomFocusTraversal.absoluteFrame)
                    return LoomRevealRow.target(of: frame, in: scroll, viewport: LoomFocusTraversal.absoluteFrame(scroll), scale: scale).map { ($0, true) }
                }
            }
            if flash { light(shown, id: id, near: near) }
            return true
        }
        #endif
    }

    func shake(id: String, silent: Bool = false) {
        updateIfPending()
        if let root = runtime.root {
            switch LoomShakeMotion.plan(id: id, in: root, silent: silent) {
            case let .input(element, _), let .element(element, _):
                if let input = slots?.control(of: element) as? LoomNativeTextInput {
                    return silent ? input.shake(silent: true) : input.shake()
                }
            default:
                break
            }
        }
        surface.wantShake(id, whole: false, silent: silent)
    }

    func shakeWhole(id: String) {
        updateIfPending()
        LoomModalMorph.beep()
        guard let root = runtime.root, case let .whole(container, _) = LoomShakeMotion.wholePlan(id: id, in: root) else { return }
        surface.wantShake(id, whole: true, silent: true)
        if let slots { container.forEachInSubtree { slots.host(of: pageSlot($0) ?? $0)?.shake(beep: false) } }
    }

    func pulseFocus(id: String, since: TimeInterval) {
        updateIfPending()
        surface.wakeForReading()
        element(id: id).map { surface.pulse($0, since: since) }
    }
}

extension LoomView: LoomPendingRevealHost {
    func rustRevealReady(_ id: String) -> Bool? {
        runtime.pageSession?.handle.map { loom_reveal_ready($0.id, Array(id.utf8), id.utf8.count) }
    }

    func updateForMinimalReveal() { updateIfPending() }

    func revealMinimally(id: String, edge: LoomRevealEdge, previous: String?) {
        guard let session = runtime.pageSession, let page = session.handle else { return }
        let name = Array(id.utf8), anchor = Array((previous ?? "").utf8)
        guard loom_scroll_enqueue(page.id, name, name.count, edge == .top ? 5 : 6, anchor, anchor.count, 0, showsGlides, true).taken else { return }
        session.dirty = true
        LoomHostMotion.requestFrame(in: window)
    }

    private func keepingRows<Result>(_ body: ((String) -> Element?) -> Result) -> Result {
        let session = surface.session, kept = session.keptElements
        defer { session.keptElements = kept }
        return body { id in
            guard let row = element(id: id) ?? runtime.realizeRow(withId: id) else { return nil }
            session.keptElements.append(row)
            updateIfPending()
            return element(id: id)
        }
    }
}
#endif
