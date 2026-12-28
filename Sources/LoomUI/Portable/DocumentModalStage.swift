import Foundation
import LoomCore
import LoomNavigation

final class LoomModalStage {
    let window: LoomPlatformWindow
    let parentView: LoomPlatformView?
    var presents: ((LoomPlatformWindow) -> Bool)?
    private(set) weak var held: LoomPlatformView?
    private let source: (() -> LoomPlatformView?)?
    private let region: (() -> LoomDocumentModal.Region?)?

    init(window: LoomPlatformWindow, parentView: LoomPlatformView?, source: (() -> LoomPlatformView?)?, region: (() -> LoomDocumentModal.Region?)?) {
        (self.window, self.parentView) = (window, parentView)
        (self.source, self.region) = (source, region)
    }

    var hasSource: Bool { source != nil }
    var hasRegion: Bool { region != nil }
    var root: LoomHost? { parentView ?? window.contentView }
    var bounds: CGRect? { root?.bounds }

    func morphCandidate() -> LoomPlatformView? {
        source?().flatMap { offersMorph($0, $0.bounds, isHeld: $0 === held) ? $0 : nil }
    }

    func morphRegionCandidate() -> LoomDocumentModal.Region? {
        region?().flatMap { offersMorph($0.view, $0.rect) ? $0 : nil }
    }

    private func offersMorph(_ view: LoomPlatformView, _ rect: CGRect, isHeld: Bool = false) -> Bool {
        ModalMorphSource.accepts(inWindow: view.window === window, held: isHeld, hidden: view.isHiddenOrHasHiddenAncestor, bounds: rect)
    }

    func hold(_ view: LoomPlatformView) -> () -> Void {
        held = view
        return LoomDocumentModal.host.hold(view)
    }

    func letGo() { held = nil }

    func insertionAnchor(in root: LoomHost, isOverlay: Bool) -> LoomHost? {
        modalInsertionAnchor(
            isOverlay: isOverlay, subviews: { root.appKitView?.subviews ?? [] },
            isOverlayRoot: LoomDocumentModal.isOverlayRoot, isExternalOverlayRoot: { LoomDocumentModal.host.overlayRoot($0) },
            floatsAbove: LoomDocumentModal.host.floatsAbove
        )
    }

    func focus(_ target: LoomFocusTarget?) { window.makeFirstResponder(target as? LoomPlatformResponder) }

    func rect(fromScreen rect: CGRect, in view: LoomPlatformView) -> CGRect {
        view.convert(window.rect(fromScreen: rect), from: nil)
    }
}

extension LoomHost {
    func addHost(_ child: LoomHost, below sibling: LoomHost? = nil) {
        guard let parent = appKitView, let child = child.appKitView else { return }
        if let sibling = sibling?.appKitView {
            parent.addSubview(child, positioned: .below, relativeTo: sibling)
        } else {
            parent.addSubview(child)
        }
    }
}

extension LoomDocumentModal {
    static func hideSource<Source: ModalHeldSource>(_ view: Source) -> () -> Void {
        let hold = ModalSourceHold<Source>()
        hold.hold(view)
        return hold.release
    }
}

extension LoomDocumentModalView {
    private typealias Plan = LoomDocumentModalViewPlan
    private func layout(_ id: String) -> CGRect? { loomView.pageRect(id, skipHidden: false, layoutOnly: true) }

    public var containerElement: Element? { loomView.element(id: Plan.containerElementID) }
    public var containerFrame: CGRect { Plan.resolvedFrame(elementFrame: layout(Plan.containerElementID)) }
    public var pageFrame: CGRect { LoomDocumentModal.relativeFrame(layout(Plan.pageElementID), container: containerFrame, missing: clipFrame) }
    public var clipFrame: CGRect { LoomDocumentModal.relativeFrame(layout(Plan.contentElementID), container: containerFrame, missing: containerHost.bounds) }

    func syncContainer() {
        switch containerBinding.update(containerElement, isMorphing: isMorphing) {
        case .unchanged: break
        case let .attach(element):
            if Plan.shouldAttachContainer(isAttached: containerHost.superview != nil) { loomView.addSubview(containerHost) }
            loomView.setPresentationHosts([(element, containerHost)])
        case .detach:
            loomView.setPresentationHosts([])
            containerHost.removeFromSuperview()
        }
    }
}

struct ModalLiveControl {
    let layer: LoomPlatformLayer
    let host: LoomPlatformView
}

extension ModalMorphOrigin.Control where Image == LoomPixelImage, Corners == LoomPlatformCorners, Live == ModalLiveControl {
    init(view: LoomPlatformView, isHeld: Bool, in target: LoomPlatformView, shape: @escaping (LoomPlatformView) -> (radius: CGFloat, corners: LoomPlatformCorners)) {
        let source = view as? LoomMorphLiveLandingSource
        self.init(isHeld: isHeld, landsLive: source != nil, live: {
            guard let layer = source?.morphLandingLayer, let host = view.superview else { return nil }
            return ModalLiveControl(layer: layer, host: host)
        }, shape: {
            let rect = target.convert(view.bounds, from: view)
            let outline = shape(view)
            return .init(rect: rect, radius: outline.radius, corners: outline.corners)
        })
    }

    init(region: LoomDocumentModal.Region, isHeld: Bool, in target: LoomPlatformView) {
        self.init(isHeld: isHeld, landsLive: region.landingLayer != nil, live: {
            region.landingLayer?().map { ModalLiveControl(layer: $0, host: region.view) }
        }, shape: {
            .init(rect: target.convert(region.rect, from: region.view), radius: region.cornerRadius, corners: LoomModalMorph.allCorners)
        })
    }
}
