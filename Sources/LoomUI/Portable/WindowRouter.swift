import Foundation
import LoomCore
import LoomNavigation

public protocol LoomRoutedWindow: LoomHostWindow {
    var router: LoomWindowRouter { get }
    var blocksSwipe: ((LoomPlatformWindow) -> Bool)? { get set }
    var acceptFirstMouse: Bool { get }
    func applyResponder()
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

    package func keepField(for owner: AnyObject?, in view: LoomHostView? = nil) {
        guard let owner, hasTextResponder else { return }
        let field = LoomFocusReturn(focusTarget, host: focusedHost)
        if let view, field.host?.isInside(view) != true { return }
        router.keep(field, for: owner)
    }

    public func applyResponder(for event: LoomInputEvent?) {
        for target in router.responderTargets(for: event) {
            guard let target = target(), target !== focusTarget else { return }
            if let view = (target as? LoomViewInput)?.view ?? target as? LoomHostView, view.window !== self { continue }
            makeFirstResponder(target)
            return
        }
    }

    public func send(_ event: LoomInputEvent) -> Bool {
        if (self as? LoomPresentedWindow)?.ignoresMouseEvents == true {
            switch event.eventKind {
            case .keyDown, .keyUp, .modifiersChanged, .other: break
            default: return false
            }
        }
        return LoomPortableInput.shared.deliver(event, to: route)
    }

    public func announce(_ event: LoomInputEvent) -> Bool {
        LoomPortableInput.shared.deliver(event) {
            mouseLocationOutsideOfEventStream = $0.locationInWindow
            return router.pointer($0, blocksSwipe: { false })
        }
    }

    private static let longestChain = 8

    private func route(_ event: LoomInputEvent) -> Bool {
        if event.eventKind == .keyDown {
            if LoomKeyNames.navigation(event.keyCode) == "escape" {
                if cancelTextDrag() { return true }
                if let input = focusedTextInput, input.isComposingText { return input.takesKey(event) }
            }
            return router.key(event, isKeyWindow: { isKeyWindow }) == .invoked || focusedTextInput?.takesKey(event) == true
        }
        guard event.eventKind != .keyUp, event.eventKind != .modifiersChanged else { return router.pointer(event, blocksSwipe: { false }) }
        if event.eventKind == .exited { pointerLeft(at: event.locationInWindow) } else { mouseLocationOutsideOfEventStream = event.locationInWindow }
        let scrolls = event.eventKind == .scroll, swiped = scrolls && router.isSwiping && event.eventPhase != .began
        if event.eventKind == .secondaryDown { router.abortSwipe() }
        if event.eventKind == .primaryDown { dragTarget = nil }
        let taken = router.pointer(event, blocksSwipe: { blocksSwipe?(self) == true }) || swiped || (scrolls && router.isSwiping)
        LoomPointerTracking.track(event, in: self, reportsMoves: !taken)
        if taken { return true }
        if event.eventKind == .primaryDown { router.dropsPress = !(isKeyWindow && LoomPortableInput.shared.isActive) && viewUnder(event)?.takesFirstPress(event) == false }
        let isPress = [.primaryDown, .primaryDragged, .primaryUp].contains(event.eventKind)
        if router.dropsPress, isPress { return true }
        if let taken = takesTextPress(event) { return taken }
        let receiver = LoomPointerTracking.receiver(of: event, in: self)
        if event.eventKind == .primaryDragged || event.eventKind == .primaryUp, let held = dragTarget as? LoomMagnifyView, held.window === self {
            if event.eventKind == .primaryUp { dragTarget = nil }
            return held.takesPointer(event)
        }
        let path = sequence(first: receiver, next: { $0?.superview })
        if let modal = path.first(where: { $0 is LoomModalView || $0 is LoomView || $0 is LoomMagnifyView }) as? LoomModalView {
            modal.deliver(event)
            return event.eventKind != .exited && (event.eventKind != .scroll || modal.traits.blocksScroll)
        }
        if event.eventKind == .secondaryDown { return receiver?.responderChain.lazy.compactMap { $0 as? LoomView }.first?.takesOffered(event) == true }
        let hit = chain(from: receiver).first { ($0 as? LoomView)?.takesOffered(event) == true }
        if event.eventKind == .primaryDown { LoomPortableInput.shared.pressedText = (hit as? LoomView).flatMap { $0.documentTextInput == nil ? nil : $0 } }
        if hit != nil { return true }
        let taker = path.first { view in
            guard isPress, let page = view as? LoomView else { return (view as? LoomMagnifyView)?.takesPointer(event) == true }
            return event.eventKind != .primaryDown || page.takesClick(at: page.convert(event.locationInWindow, from: nil))
        } ?? nil
        if event.eventKind == .primaryDown { dragTarget = taker }
        return taker is LoomMagnifyView
    }

    private func viewUnder(_ event: LoomInputEvent) -> LoomView? {
        chain(from: root.hitTest(event.locationInWindow)).lazy.compactMap { $0 as? LoomView }.first
    }

    func chain(from hit: LoomHostView?) -> some Sequence<LoomHostView> {
        sequence(state: hit) { next -> LoomHostView? in
            defer { next = next?.chosenResponder }
            return next
        }.prefix(Self.longestChain)
    }
}
#endif
