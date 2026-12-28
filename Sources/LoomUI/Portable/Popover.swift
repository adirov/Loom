import Foundation
import LoomCore
import LoomLayoutPlans

extension LoomView {
    public func visiblePopoverAnchor(_ id: String) -> CGRect? { popoverTarget(id)?.rect }

    public func popoverLocation(_ id: String) -> (() -> CGRect?)? {
        guard let held = popoverTarget(id)?.receipt else { return nil }
        return { [weak self] in self?.popoverTarget(id, holding: held)?.rect }
    }

    func popoverTarget(_ id: String, holding receipt: Value? = nil) -> (rect: CGRect, receipt: Value)? {
        guard !id.isEmpty, !isHiddenOrHasHiddenAncestor, let page = presentedPage else { return nil }
        let slide = pageSlide
        func handle(_ generation: UInt64, _ identity: UInt64) -> Value { .list([.int(Int(truncatingIfNeeded: generation)), .int(Int(truncatingIfNeeded: identity))]) }
        var held = receipt
        #if os(macOS) && !LOOM_PORTABLE
        if held == nil, let opening = rustPage?.openingIdentity(id) { held = handle(page.id, opening) }
        #endif
        guard var reader = page.observe([.string("popoverAnchor"), .string(id), slide.0, .double(slide.1), held ?? .null]),
              let generation = reader.integer(8), let identity = reader.integer(8), let frame = reader.rect(), reader.isAtEnd else { return nil }
        let rect = viewRect(fromProjection: frame).intersection(visibleRect)
        return rect.isEmpty ? nil : (rect, handle(generation, identity))
    }

    @discardableResult
    public func presentPopover(_ content: LoomView, at id: String, size: CGSize, edge: LoomPopoverEdge = .below,
                               arrow: Bool = true, transient: Bool = true, closeOnMouseExit: Bool = false, animated: Bool = true) -> LoomModalView? {
        guard let target = popoverTarget(id), LoomPopoverAnchorPolicy.canPresent(
            hasParent: window?.contentView != nil, isDescendant: isDescendant(of: content), hasSuperview: content.superview != nil,
            hasAnchor: true, size: size), let parent = window?.contentView else { return nil }
        anchoredPopover?.close(.noneDelayed(0))
        let anchor = LoomPopoverAnchor(source: self, id: id, receipt: target.receipt, edge: edge, arrow: arrow, transient: transient)
        var style = LoomModalView.Style(dim: nil, background: content.theme.color(nil, default: "background"), cornerRadius: LoomPopoverAnchorPolicy.defaultCornerRadius)
        style.anchor = anchor
        let modal = LoomModalView.present(content, size: size, in: parent, style: style, appear: .alpha, animated: animated)
        guard modal.isPresented else { return nil }
        anchoredPopover = modal; anchor.observe(modal, closeOnMouseExit: closeOnMouseExit)
        return modal
    }
}

final class LoomPopoverAnchor: ModalAnchor {
    weak var source: LoomView?
    let id: String, receipt: Value, edge: LoomPopoverEdge, arrow: Bool, transient: Bool
    private var scroll: Int?, resign: LoomEventMonitor?
    private(set) var pointer: LoomLayerHost?, exitArea: LoomEventMonitor?

    init(source: LoomView, id: String, receipt: Value, edge: LoomPopoverEdge, arrow: Bool, transient: Bool) {
        (self.source, self.id, self.receipt, self.edge, self.arrow, self.transient) = (source, id, receipt, edge, arrow, transient)
    }

    func observe(_ modal: LoomModalView, closeOnMouseExit: Bool) {
        if closeOnMouseExit { exitArea = modal.trackExit(of: modal.containerView) }
        scroll = source?.addScrollObserver(strips: true) { [weak modal] _ in modal?.refreshAnchor() }
        if transient, let window = modal.window {
            resign = LoomView.input.onKeyLoss(of: window) { [weak modal] in modal?.close(.noneDelayed(0)) }
        }
    }

    func detach() {
        if let scroll { source?.removeScrollObserver(scroll) }
        resign?.cancel(); exitArea?.cancel()
        (exitArea, scroll, resign) = (nil, nil, nil)
    }

    deinit { detach() }

    func frame(in modal: LoomModalView, size: CGSize) -> CGRect? {
        guard let source, LoomPopoverAnchorPolicy.hasValidSourceWindow(sourceHasWindow: source.window != nil, sameWindow: source.window === modal.window),
              let rect = source.popoverTarget(id, holding: receipt)?.rect else { return nil }
        let anchor = LoomPopoverAnchorPolicy.clippedAnchor(modal.view.convert(rect, from: source), bounds: modal.bounds)
        guard let placement = PopoverPlacement(size, at: anchor, in: modal.bounds.size, edge: edge, arrow: arrow,
                                               cornerRadius: modal.style.cornerRadius) else { return nil }
        if arrow, let content = modal.content as? LoomView {
            if pointer == nil {
                let host = LoomLayerHost(document: LoomPlans.floating, theme: content.theme, initialState: ["edge": .string(placement.side)],
                                         size: placement.arrow.size, trust: .app, scale: modal.window?.backingScaleFactor)
                modal.containerView.layer?.addSublayer(host.layer)
                pointer = host
            }
            if let pointer {
                LoomLayerTransaction.still {
                    pointer.layer.position = placement.arrowOrigin
                    pointer.size = placement.arrow.size
                    pointer.set("edge", .string(placement.side)); pointer.updateNow()
                }
            }
        }
        return placement.body
    }
}
