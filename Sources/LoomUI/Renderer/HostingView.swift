import Foundation
import LoomCore
#if LOOM_PORTABLE
@_spi(LoomDesktop) import LoomUI

extension Screen {
    func hostInHitShape(_ e: Element, _ p: CGPoint) -> Bool { hostingView?.inHitShape(e, p) ?? e.inHitShape(p) }
    var allowsPressScaling: Bool { LoomView.allowsPressScaling }
    var ignoresPointer: Bool { hostingView.map { $0.window == nil || sequence(first: $0 as LoomHostView, next: \.superview).contains { !$0.userInteractionEnabled } } == true }
    func beforePress(_ p: CGPoint) -> CGPoint { hostingView?.placeBeforePress(p) ?? p }
    var hostBounces: Bool { hostingView?.scrollElasticity != LoomScrollElasticity.none }
    var hostRow: Element? { hostingView?.accessibilityRow }
    func hostRaises(_ e: Element) -> Bool { hostingView?.raises(e) != false }
    func hostTakesRaised(_ p: CGPoint, over scroll: ObjectIdentifier) -> Bool { hostingView?.takesRaisedPress(at: p, over: scroll) == true }
    var hostLeavesOut: (Element) -> Bool { hostingView?.leavesOutAccessibilityRow() ?? { _ in false } }
    func hostFocuses(_ e: Element) { hostingView?.focusHostedControl(e) }
    func hostShows(_ e: Element) -> Bool { hostingView?.prepareAccessibilityRowAction(e) != false }
    func hostKeepsFocus(at p: CGPoint) -> Bool { hostingView?.preservesPointerFocus?(p) == true }
    var hostTakesFocus: Bool { hostingView?.acceptsFocus != false }
    var hearsPointer: Bool { hostingView?.hearsPointer != false }
    private static let fieldCommands: [String: LoomFieldCommand] = ["escape": .cancel, "backspace": .deleteBackward, "enter": .submit]
    func hostFieldCommand(_ name: String, modifiers: UInt32) -> (() -> Bool)? {
        guard modifiers & (4 | 16) == 0, let command = Self.fieldCommands[name], let take = hostingView?.onHostFieldCommand else { return nil }
        return { take(command) }
    }
    var allowsKeys: Bool { hostingView.map(LoomDocumentModal.allowsKeys) ?? true }
    var hostHasFocus: Bool {
        guard let view = hostingView, let window = view.window else { return true }
        return window.focusTarget === view && view.isReachable && allowsKeys
    }
    func checksWindowPointer(_ e: Element) -> Bool { hostingView?.checksWindowPointer(e) == true }
    func pressedHit(_ e: Element, at p: CGPoint) -> CGPoint? { hostingView.map { $0.pressedHit(e, at: p) } ?? hit(p, { $0 === e })?.local }
    func passSecondary() { LoomPortableInput.shared.currentEvent.map { hostingView?.nextResponder?.rightMouseDown(with: $0) } }
    func windowPointerHit(_ e: Element, at p: CGPoint) -> CGPoint? {
        hostingView.flatMap { $0.windowPointerHit(e, in: $0.window, at: $0.convert(p, to: nil))?.local }
    }
    func pressOutsideGlass(_ e: Element, at p: CGPoint) { hostingView?.pressOutsideGlass(e, at: p) }
    func dragOutsideGlass(to p: CGPoint) { if painter.toggleDrag == nil { hostingView?.dragOutsideGlass(to: p) } }
    func releaseOutsideGlass() { hostingView?.releaseOutsideGlass() }
    var hostLoopPause: Value { hostingView.map { view in view.pausedLoops().map { $0(runtime.root) ? .bool(true) : view.inactivePauseRootId.map(Value.string) ?? .bool(false) } ?? .bool(false) } ?? .null }
    func cancelHostedRowEntrance(of element: Element) { hostingView.map { LoomRowMotion.cancelEntrance(of: element, in: $0) } }
}

extension LoomHostView {
    static func reachableRoots(in root: LoomHostView) -> [LoomHostView]? { LoomMenuWindow.accessibilityChildren(of: root) ?? LoomDocumentModal.accessibilityChildren(of: root) }
    var coversPanes: Bool {
        self is LoomMenuPanel || self === (superview as? LoomModalView)?.containerView || self === (superview?.superview as? LoomDocumentModalView)?.containerHost
    }

    var isReachable: Bool { window.map { $0.system?.hasSheetOrMenu($0) != true && Self.reachableRoots(in: $0.root)?.contains { isDescendant(of: $0) } != false } ?? true }
}
#else
extension Screen {
    func hostInHitShape(_ e: Element, _ p: CGPoint) -> Bool { e.inHitShape(p) }
    var allowsPressScaling: Bool { true }
    var ignoresPointer: Bool { false }
    var pressedHost: PressedHost? { nil }
    func beforePress(_ p: CGPoint) -> CGPoint { p }
    var hostBounces: Bool { true }
    var hostRow: Element? { nil }
    func hostRaises(_ e: Element) -> Bool { true }
    func hostTakesRaised(_ p: CGPoint, over scroll: ObjectIdentifier) -> Bool { false }
    var hostLeavesOut: (Element) -> Bool { { _ in false } }
    func hostFocuses(_ e: Element) {}
    func hostShows(_ e: Element) -> Bool { true }
    func hostKeepsFocus(at p: CGPoint) -> Bool { false }
    var hostTakesFocus: Bool { true }
    var hearsPointer: Bool { true }
    func hostFieldCommand(_ name: String, modifiers: UInt32) -> (() -> Bool)? { nil }
    var hostHasFocus: Bool { true }
    var allowsKeys: Bool { true }
    func checksWindowPointer(_ e: Element) -> Bool { false }
    func pressedHit(_ e: Element, at p: CGPoint) -> CGPoint? { hit(p, { $0 === e })?.local }
    func passSecondary() {}
    func windowPointerHit(_ e: Element, at p: CGPoint) -> CGPoint? { nil }
    func pressOutsideGlass(_ e: Element, at p: CGPoint) {}
    func dragOutsideGlass(to p: CGPoint) {}
    func releaseOutsideGlass() {}
    var hostLoopPause: Value { .null }
    func cancelHostedRowEntrance(of element: Element) {}
}
#endif
