import Foundation
import LoomCore

final class LoomChildDocumentControl: LoomHostProvider {
    let child: LoomView
    let nativeHost: LoomHost
    let followsAncestorOpacity: Bool
    let followsAncestorMotion: Bool
    let followsAncestorTransforms: Bool
    let drawsOutsideFrame: Bool
    let hitPolicy: LoomNativeHitPolicy
    private var state: Value
    private var themeIdentity: Int?

    init(child: LoomView, state: Value, spec: LoomChildDocument) {
        self.child = child
        self.state = state
        followsAncestorOpacity = spec.followsAncestorOpacity
        followsAncestorMotion = spec.followsAncestorMotion
        followsAncestorTransforms = spec.followsAncestorTransforms
        drawsOutsideFrame = spec.drawsOutsideFrame
        hitPolicy = spec.hitPolicy
        nativeHost = child.embeddedInHost(drawsOutsideFrame: spec.drawsOutsideFrame)
    }

    func update(_ element: Element, theme: LoomTheme, animated: Bool) {
        if LoomChildDocumentPolicy.shouldApplyTheme(previous: themeIdentity, next: theme.identity) {
            child.theme = theme
        }
        themeIdentity = theme.identity
        write(element.style.embedState)
    }

    func write(_ next: Value) {
        guard next != state else { return }
        let previous = state
        state = next
        let changed = LoomChildDocumentPolicy.writeChanges(from: previous, to: next) { name, value in
            child.runtime.set(name, value)
        }
        if changed { child.updateNow() }
    }

    func overflowingHit(at point: CGPoint, from outer: LoomPlatformView?) -> LoomPlatformView? {
        guard drawsOutsideFrame, hitPolicy != .none, let host = child.superview, !child.isHiddenOrHasHiddenAncestor else { return nil }
        let inHost = host.convert(point, from: outer)
        guard !child.frame.contains(inHost) else { return nil }
        let local = child.convert(inHost, from: host)
        for sub in child.subviews.reversed() where !sub.isHidden {
            if let hit = sub.hitTest(local) { return hit }
        }
        return hitPolicy == .view && child.hitsControl(at: local) ? child : nil
    }
}

extension LoomView {
    public func childView(id: String) -> LoomView? { element(id: id).flatMap(childDocumentControl)?.child }

    func makeChildDocumentControl(_ e: Element) -> LoomNativeControl? {
        guard let spec = childDocuments[e.style.image] else { return nil }
        if let pending = pendingChildViews.take(for: e) { return pending }
        return LoomChildDocumentControl(child: spec.makeView(parentTrust: trust, theme: theme, state: e.style.embedState), state: e.style.embedState, spec: spec)
    }

    func measureChildDocument(_ e: Element, maxWidth: CGFloat) -> CGSize? {
        guard let spec = childDocuments[e.style.image] else { return nil }
        let control: LoomChildDocumentControl
        if let made = childDocumentControl(of: e) ?? pendingChildViews.control(for: e) {
            control = made
        } else {
            control = LoomChildDocumentControl(child: spec.makeView(parentTrust: trust, theme: theme, state: e.style.embedState), state: e.style.embedState, spec: spec)
            pendingChildViews.hold(control, for: e)
        }
        control.write(e.style.embedState)
        let child = control.child
        let width = LoomChildDocumentPolicy.measurementWidth(maxWidth)
        return child.layoutEngine.size(child.runtime.root, CGSize(width: width, height: .infinity))
    }
}
