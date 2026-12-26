#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomCoreAnimation
import LoomNavigation

public typealias LoomSplitCursor = String
public typealias LoomSplitDirection = LoomInterfaceDirection

extension LoomSplit.Host {
    static let leftCursor = "resizeLeft", rightCursor = "resizeRight"
    static var reducesMotion: Bool { LoomView.input.reducesMotion }

    func beginHandleLiveResize(in view: LoomView) {
        guard endResize == nil, !view.inLiveResize else { return }
        endResize = { [weak view] in view?.liveResizeChanged(false) }
        view.liveResizeChanged(true)
    }

    static func position(_ view: LoomHostView) -> CGPoint? { view.frame.origin }
    static func movingPosition(_ view: LoomHostView) -> CGPoint? { view.isSliding ? view.shownFrame.origin : nil }
    static func isShowing(_ window: LoomViewWindow) -> Bool { window.isVisible && window.isOccluded != true }

    func roundTrailing(_ radius: CGFloat) { trailingContainer.cornerRadius = radius }

    func slide(_ view: LoomHostView, from previous: CGPoint, _ metrics: LoomRecord) {
        view.stopSliding()
        let offset = CGPoint(x: previous.x - view.frame.minX, y: previous.y - view.frame.minY)
        guard offset != .zero else { return }
        let curve = metrics.layoutName("sidebarCurve")
        view.slide(from: offset, .named(curve == "easeInEaseOut" ? "easeInOut" : curve, metrics.dimension("slide")), completion: nil)
    }
}

extension LoomSplit {
    func configurePlatformHost() {
        view.setPointerCursor { [weak self] point in self?.hoverCursor(at: point) }
    }

    func showResizeCursor() {}
}
#endif
