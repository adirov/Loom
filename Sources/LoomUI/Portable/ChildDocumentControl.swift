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
        if LoomChildDocumentPolicy.shouldApplyTheme(previous: themeIdentity, next: theme.identity) { child.theme = theme }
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
    public func childView(id: String) -> LoomView? {
        let matches = childSlots.filter { $0.style.id == id }
        return matches.count == 1 ? childDocumentControl(of: matches[0])?.child : nil
    }

    func makeChildDocumentControl(_ e: Element, measuring target: Element? = nil) -> LoomChildDocumentControl? {
        guard let spec = childDocuments[e.style.image] else { return nil }
        if let target, let child = childDocumentControl(of: target) ?? pendingChildViews.control(for: target) { return child }
        if target == nil, let pending = pendingChildViews.take(for: e) { return pending }
        let state = e.style.embedState
        let child = LoomChildDocumentControl(child: spec.makeView(parentTrust: trust, theme: theme, state: state), state: state, spec: spec)
        if let target { pendingChildViews.hold(child, for: target) }
        return child
    }

    func measureChildDocument(_ e: Element, maxWidth: CGFloat, slot: Element? = nil) -> CGSize? {
        guard let control = makeChildDocumentControl(e, measuring: slot ?? e) else { return nil }
        control.write(e.style.embedState)
        return control.child.measurePage(in: CGSize(width: LoomChildDocumentPolicy.measurementWidth(maxWidth), height: .infinity))
    }
}
