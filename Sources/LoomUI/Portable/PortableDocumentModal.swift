#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomCoreAnimation
import LoomNavigation

public typealias LoomPlatformLayer = SimpleLayer

extension SimpleLayer: Equatable {
    public static func == (a: SimpleLayer, b: SimpleLayer) -> Bool { a === b }
}

public typealias LoomPlatformCorners = CACornerMask

public enum LoomModalMorph {
    public static let allCorners = LoomPlatformCorners.all
    public static var reduceMotion: () -> Bool = { LoomPortableInput.shared.reducesMotion }
    public static var beep: () -> Void = {}
    public static var arrowCursor: () -> Void = {}
}

extension LoomDocumentModal {
    static let platform = PlatformHost(morph: engineMorph, hold: { hideSource($0) }, arrowCursor: { LoomModalMorph.arrowCursor() }, prepare: { _, attach in attach(); return {} }, controlShape: { LoomModalMorph.controlShape($0) })

    static func engineMorph(_ request: MorphRequest) -> LoomDocumentModalMorphing? {
        if let bubble = LoomModalBubble(request) { return bubble }
        request.completion()
        return nil
    }
}

extension LoomHostView: ModalHeldSource {
    var hostsVisualEffect: Bool { false }

    var heldOpacity: Float? {
        get { Float(alphaValue) }
        set { if let newValue { alphaValue = CGFloat(newValue) } }
    }

    func holdDidChange(_ isHeld: Bool) { (self as? LoomMorphHoldObserving)?.morphHoldDidChange(isHeld) }
}

extension LoomHost {
    func place(at origin: CGPoint) { frame.origin = origin }
}

extension LoomHostWindow {
    public var canStayOnTop: Bool { LoomPresentedWindow.presenter?.supportsOnTop == true }
    var isComposing: Bool {
        if let view = focusTarget as? LoomView, view.isComposingText { return true }
        if let input = focusTarget as? LoomViewInput, input.view?.isComposingText == true { return true }
        return (self as? LoomViewWindow)?.system?.isComposingText == true
    }
}

public typealias LoomDocumentModalBase = LoomHostView

extension LoomDocumentModalView {
    public var view: LoomHostView { self }
    var outline: CGFloat { get { cornerRadius } set { cornerRadius = newValue } }

    static func of(_ view: LoomHostView) -> LoomDocumentModalView? { view as? LoomDocumentModalView }

    static func makeContentView() -> LoomHostView {
        let view = LoomHostView(frame: .zero)
        view.isEventLess = true
        return view
    }

    func layerRect(_ rect: CGRect) -> CGRect { rect }
    func configureChrome() {}
    func attachContainerHost() { loomView.takeSubview(containerHost) }
    func prepareContentRefresh() { loomView.updateNow() }
    public static func joinRunLoopCommit() {}
}
#endif
