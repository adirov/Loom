#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomCoreAnimation
import LoomNavigation

public typealias LoomSplitCursor = String

extension LoomSplit.Host {
    static let leftCursor = "resizeLeft", rightCursor = "resizeRight"
    static var reducesMotion: Bool { LoomView.input.reducesMotion }

    func beginHandleLiveResize(in view: LoomView) {
        guard endResize == nil, !view.inLiveResize else { return }
        endResize = { [weak view] in view?.liveResizeChanged(false) }
        view.liveResizeChanged(true)
    }

    static func isShowing(_ window: LoomViewWindow) -> Bool { window.isVisible && window.isOccluded != true }

    func roundTrailing(_ radius: CGFloat) { trailingContainer.cornerRadius = radius }
}

extension LoomSplit {
    public var userInterfaceLayoutDirection: LoomInterfaceDirection {
        get { rightToLeft ? .rightToLeft : .leftToRight }
        set {
            host.explicitRightToLeft = newValue == .rightToLeft
            needsLayout = true
        }
    }

    func configurePlatformHost() {
        view.setPointerCursor { [weak self] point in self?.hoverCursor(at: point) }
    }

    func showResizeCursor() {}
}
#endif
