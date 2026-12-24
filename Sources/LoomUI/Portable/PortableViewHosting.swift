#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

extension LoomModalMorphContext {
    static func picture(of host: LoomHost, _ rect: CGRect) -> LoomPixelImage? { LoomModalMorph.controlImage(host, rect: rect) }
    public static var current: (() -> LoomHostView?)? { sources.current.map { source in { source() as? LoomHostView } } }
    public static func consumeOwner() -> LoomHostView? { takeOwner() as? LoomHostView }
}

public extension LoomModalMorph {
    static func controlImage(_ host: LoomHost, rect: CGRect? = nil) -> LoomPixelImage? { nil }
    static func controlShape(_ host: LoomHost, coverageRatio: CGFloat = 0.7) -> (radius: CGFloat, corners: LoomPlatformCorners) { (host.hostView?.cornerRadius ?? 0, .all) }
}

public extension LoomModalView {
    static var windowRedirect: ((LoomViewWindow) -> LoomViewWindow)?
    static var parentViewRedirect: ((LoomViewWindow) -> LoomHostView?)?
}

extension LoomSpinnerBinding {
    public static var presentToast: ((LoomHostWindow, Bool, @escaping () -> Void) -> (() -> Void)?)?
}

private extension LoomDrawerCurvePlan {
    var stageTiming: LoomStageTiming {
        switch self {
        case .linear: return LoomStageTiming(name: .linear)
        case .easeIn: return LoomStageTiming(name: .easeIn)
        case .easeOut: return LoomStageTiming(name: .easeOut)
        case .easeInOut: return LoomStageTiming(name: .easeInEaseOut)
        case let .cubic(x1, y1, x2, y2): return LoomStageTiming(controlPoints: x1, y1, x2, y2)
        }
    }
}

public struct LoomDrawerMotion {
    public let duration: TimeInterval
    public let enter, exit: LoomStageTiming

    public static func named(_ curve: String?, milliseconds: Double? = nil) -> LoomDrawerMotion {
        let plan = LoomDrawerMotionPlan.named(curve, milliseconds: milliseconds)
        return LoomDrawerMotion(duration: plan.duration, enter: plan.enter.stageTiming, exit: plan.exit.stageTiming)
    }

    public func move(_ host: LoomHost, to frame: CGRect) {
        guard let view = host.hostView else { return }
        let from = view.shownFrame.origin
        view.frame = frame
        guard duration > 0, from != frame.origin else { return }
        view.slide(from: CGPoint(x: from.x - frame.minX, y: from.y - frame.minY), .named("easeOut", duration), completion: nil)
    }
}

public extension LoomView {
    static func releaseActivePointerLock() { releasePointerLocks() }

    func reload(context: LoomUIContext, document: Document, bindLazyRowResources: ((LoomView) -> Void)? = nil) {
        update(context: context, document: document)
        bindLazyRowResources?(self)
    }

    static let keyFieldKeyCodes: [UInt16] = [48, 123, 124]
    static func keyModifiers(_ flags: LoomModifierFlags) -> Value { flags.names }

    @discardableResult
    func paste(_ text: String) -> Bool {
        guard runtime.document.handlers.contains(where: { $0.name == "paste" }), let id = focusedFieldId else { return false }
        return handleTaking("paste", [.string(id), .string(element(id: id)?.style.secretField.isEmpty == false ? "" : text)])
    }

    static var busyLoadingText: String { get { LoomBusyTexts.loading } set { LoomBusyTexts.loading = newValue } }
    static var busyDoneText: String { get { LoomBusyTexts.done } set { LoomBusyTexts.done = newValue } }
    static var isReplacingAppearance: Bool { LoomAppearance.isChanging }
    static func protectOpeningPress(in window: LoomHostWindow?) { LoomOpeningPress.current(in: window)?.protect() }
    func announceLayoutChange(focusingFirst: Bool = false) { postLayoutChange() }
    func adoptBacking(of window: LoomViewWindow?) {}

    func mouseMoved(with event: LoomInputEvent) {
        _ = surfaceTakes(event)
        onHostPointerMove?(convert(event.locationInWindow, from: nil))
    }

    func mouseExited(with event: LoomInputEvent) {
        _ = surfaceTakes(event)
        onHostPointerMove?(nil)
    }

    func preferLayerBackedListRendering() {}

    @discardableResult
    func reveal(id: String, animated: Bool = true, flash: Bool = true) -> Bool {
        cancelPendingMinimalReveal()
        updateNow()
        return keepingRows { row in
            guard let shown = row(id), !shown.style.hidden else { return false }
            guard let scroll = LoomRevealFlashGeometry.scrollAncestor(shown) else { return true }
            settle(scroll) {
                let frame = LoomRevealFlashGeometry.revealRowFrame(shown, absoluteFrame: LoomFocusTraversal.absoluteFrame), viewport = LoomFocusTraversal.absoluteFrame(scroll)
                let step = LoomRevealRow.step(to: frame, in: scroll, viewport: viewport, scale: window?.backingScaleFactor ?? LoomRevealRuntimePlan.defaultRasterScale, shownOffset: nil)
                guard case let .jumps(target) = step else { return nil }
                return target
            }
            return true
        }
    }

    func shake(id: String, silent: Bool = false) {
        updateIfPending()
        surface.wantShake(id, silent: silent)
    }

    func shakeWhole(id: String) { shake(id: id) }
}

extension LoomView: LoomPendingRevealHost {
    func updateForMinimalReveal() { updateIfPending() }
    func revealMinimally(id: String, edge: LoomRevealEdge, previous: String?) {
        keepingRows { row in
            guard let shown = row(id), let scroll = LoomMinimalRevealAlignment.scroll(hiding: shown) else { return }
            let alignment = LoomMinimalRevealAlignment(row: shown, scroll: scroll, edge: edge, previous: previous.flatMap(row), presentedOffset: nil)
            settle(scroll) { alignment.nextOffset }
        }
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

    private func settle(_ scroll: Element, at nextOffset: () -> CGFloat?) {
        surface.stopGlide(of: scroll)
        for _ in 0..<32 {
            guard let target = nextOffset() else { break }
            self.scroll(scroll, toOffset: target, animated: false)
            updateNow(preservingScrollOffsetOf: scroll)
        }
        reportScrolling()
    }
}

enum LoomBusyTexts {
    static var loading = "Loading", done = "Done"
}
#endif
