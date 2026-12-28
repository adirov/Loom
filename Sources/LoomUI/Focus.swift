import Foundation
import LoomCore

extension LoomView {
    var isPassivePreview: Bool {
        var parent = superview
        while let view = parent {
            if (view as? LoomNativeContainerView)?.surface?.passive == true { return true }
            parent = view.superview
        }
        return false
    }

    func focusables(keeping kept: Element? = nil) -> [Element] { LoomFocusTraversal.order(in: runtime, keeping: kept, isInteractive: isInteractive) }

    func clearFocusOutsideSelection() {
        if let focused, !LoomFocusTraversal.isVisible(focused, in: runtime, forTab: false) { focus(nil) }
    }

    public func absoluteFrame(_ e: Element) -> CGRect { LoomFocusTraversal.absoluteFrame(e) }

    public func moveFocus(forward: Bool) {
        guard LoomDocumentModal.allowsKeys(self) else { return }
        rustPage?.tab(forward: forward)
    }

    public func focus(_ e: Element?) { applyFocus(e, identity: nil) }

    func applyFocus(_ e: Element?, identity: UInt64?) {
        if FocusPlan.request(e, isPassive: isPassivePreview) == .ignore { return }
        let announces = focused !== e && window?.firstResponder === self
        rustPage?.trackFocus(e, identity: identity)
        focused = e
        defer { publishFocusedField() }
        guard let e else { focusRing.isHidden = true; return }
        if rustPage?.tabTarget !== e, rustPage?.hostedInput(for: e) == nil { wakeSwiftLayout(id: e.style.id) }
        guard takeFirstResponder(for: e) else { focusRing.isHidden = true; focusRing.removeFromSuperlayer(); return }
        if identity != nil { placeFocusRing(show: true) } else { revealFocused() }
        if announces, window?.firstResponder === self, readsSensitive || !accessibilityElements.isEmpty,
           let ax = accessibilityFocusedUIElement as? LoomAccessibilityElement { focusAnnouncer(ax) }
    }

    func holdsFirstResponder(for e: Element) -> Bool { FocusPlan.holdsResponder(e, input: focusedInputElement, viewResponds: window?.firstResponder === self) }

    func takeFirstResponder(for e: Element) -> Bool {
        let target = FocusPlan.responder(for: e, control: { keyFieldResponder($0) ?? materializedInput($0)?.responder }, field: textField(for:))
        switch target {
        case let .control(responder): window?.makeFirstResponder(responder)
        case let .field(field): window?.makeFirstResponder(field)
        case .view: window?.makeFirstResponder(self)
        }
        return target.keepsRing
    }

    func revealFocused() {
        guard let e = focused else { return }
        LoomFocusTraversal.reveal(e) { ancestor, delta in
            if ancestor.kind == .hscroll { scroll(ancestor, byX: delta) }
            else { scroll(ancestor, by: delta) }
        }
        placeFocusRing(show: true)
    }

    func placeFocusRing(show: Bool = false) {
        guard let e = focused, show || focusRing.superlayer != nil else { return }
        let ring = rustPage?.tabTarget === e ? rustPage?.tabRing() : LoomFocusTraversal.ring(around: e, in: runtime, drawn: projectedFrame)
        let plane = rustPage?.shownContent ?? content
        LoomLayerTransaction.begin(animated: false)
        if show {
            focusRing.borderColor = theme.color(nil, default: "accent").copy(alpha: 0.6)
            focusRing.zPosition = 1000
        }
        if focusRing.superlayer !== plane { plane.addSublayer(focusRing) }
        if let ring {
            focusRing.frame = ring.frame
            focusRing.cornerRadius = ring.radius
        }
        focusRing.isHidden = ring == nil
        LoomLayerTransaction.commit()
    }
}
