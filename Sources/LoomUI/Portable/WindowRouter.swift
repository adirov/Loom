import Foundation
import LoomCore
import LoomNavigation

public protocol LoomRoutedWindow: LoomHostWindow {
    var router: LoomWindowRouter { get }
    var blocksSwipe: ((LoomPlatformWindow) -> Bool)? { get set }
    var acceptFirstMouse: Bool { get }
    func applyResponder()
}

public extension LoomWindowBridge {
    static var routed: LoomWindowBridge {
        func window(_ window: LoomPlatformWindow) -> LoomRoutedWindow? { window as? LoomRoutedWindow }
        var bridge = LoomWindowBridge()
        bridge.inLiveSwiping = { window($0)?.router.isSwiping == true }
        bridge.navigationSwipeBlocked = { window($0)?.router.isSwipeBlocked == true }
        bridge.blocksNavigationSwipe = { host in window(host)?.blocksSwipe?(host) == true }
        bridge.abortSwiping = { window($0)?.router.abortSwipe() }
        bridge.acceptsFirstMouse = { window($0)?.acceptFirstMouse ?? true }
        bridge.ensureSwipeBlocker = { host, blocks in if let window = window(host), window.blocksSwipe == nil { window.blocksSwipe = blocks } }
        bridge.setScrollWheelHandler = { host, owner, action in
            window(host)?.router.setPointer(.scroll, with: owner, priority: .gesture) { ($0 as? LoomPlatformEvent).map(action) == true ? .invoked : .rejected }
        }
        bridge.trackSwipe = { host, view, update in window(host)?.router.track(view) { update($0 as? LoomPlatformEvent) } }
        bridge.removeAllHandlers = { window($0)?.router.removeAll(of: $1) }
        bridge.removeObserver = { window($0)?.router.removeResponder(of: $1) }
        bridge.removeKeyHandler = { window($0)?.router.removeKey($2, of: $1) }
        bridge.setKeyHandler = { host, owner, code, priority, modifiers, action in
            window(host)?.router.setKey(code, with: owner, priority: priority, modifiers: modifiers.map { LoomModifierFlags(rawValue: UInt($0.rawValue)) }) { ($0 as? LoomPlatformEvent).map(action) ?? .rejected }
        }
        bridge.setResponder = { window($0)?.router.setResponder(with: $1, priority: $2, ignoring: LoomWindowRouter.movementKeys, $3) }
        bridge.applyResponderIfNeeded = { window($0)?.applyResponder() }
        return bridge
    }
}

#if LOOM_PORTABLE
extension LoomViewWindow: LoomRoutedWindow {
    public var acceptFirstMouse: Bool { true }

    public func applyResponder() {
        for target in router.responderTargets() {
            guard let target = target() else { continue }
            makeFirstResponder(target)
            return
        }
    }

    public func send(_ event: LoomInputEvent) -> Bool { LoomPortableInput.shared.deliver(event, to: route) }

    private static let longestChain = 8

    private func route(_ event: LoomInputEvent) -> Bool {
        guard event.eventKind != .keyDown else { return router.key(event, isKeyWindow: { isKeyWindow }) == .invoked || focusedTextInput?.takesKey(event) == true }
        guard event.eventKind != .keyUp else { return false }
        mouseLocationOutsideOfEventStream = event.locationInWindow
        let scrolls = event.eventKind == .scroll, swiped = scrolls && router.isSwiping && event.eventPhase != .began
        if event.eventKind == .secondaryDown { router.abortSwipe() }
        if router.pointer(event, blocksSwipe: { blocksSwipe?(self) == true }) || swiped || (scrolls && router.isSwiping) { return true }
        if let taken = takesTextPress(event) { return taken }
        let hit = sequence(first: root.hitTest(event.locationInWindow)) { $0?.chosenResponder.map(Optional.some) }.prefix(Self.longestChain).first { ($0 as? LoomView)?.takesPointer(event) == true }
        if event.eventKind == .primaryDown { LoomPortableInput.shared.pressedText = (hit as? LoomView).flatMap { $0.documentTextInput == nil ? nil : $0 } }
        return hit != nil
    }
}
#endif
