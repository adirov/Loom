import Foundation
import LoomCore

struct LoomLiveResize {
    enum TextStep: Equatable {
        case none, startResizing, forgetWidths
    }

    enum FollowUp: Equatable {
        case none, update, refresh
    }

    private(set) var isRunning = false
    private var hasNewWidth = false

    static func margin(createMargin: CGFloat) -> CGFloat {
        max(250, createMargin + 50)
    }

    static func rowsMayWait(in lists: [Element], isMoving: (Element) -> Bool) -> Bool {
        !lists.contains { LoomRevealFlashGeometry.scrollAncestor($0).map(isMoving) ?? false }
    }

    static func layOutShownRows(_ engine: LayoutEngine, createMargin: CGFloat = 200) {
        engine.visibleResizeOnly = true
        engine.resizeMargin = margin(createMargin: createMargin)
    }

    mutating func begin() {
        isRunning = true
        hasNewWidth = false
    }

    mutating func resizeWidth(from width: CGFloat, to newWidth: CGFloat, isLive: Bool, keepsLayout: Bool) -> TextStep {
        guard newWidth != width else { return .none }
        guard isLive else { return keepsLayout ? .none : .forgetWidths }
        guard !hasNewWidth else { return .none }
        hasNewWidth = true
        return .startResizing
    }

    func isLeftOver(inLiveResize: Bool, visibleResizeOnly: Bool) -> Bool {
        !inLiveResize && (isRunning || hasNewWidth || visibleResizeOnly)
    }

    mutating func end(_ engine: LayoutEngine, relayout: Bool, committed: Bool) -> (forgetsWidths: Bool, followUp: FollowUp) {
        engine.visibleReflowOnly = false
        engine.visibleResizeOnly = false
        return end(relayout: relayout, rowsWaited: engine.takeDeferredResize(), committed: committed)
    }

    mutating func end(relayout: Bool, rowsWaited: Bool, committed: Bool) -> (forgetsWidths: Bool, followUp: FollowUp) {
        defer { self = LoomLiveResize() }
        guard relayout else { return (hasNewWidth, .none) }
        return (hasNewWidth, rowsWaited && committed ? .update : .refresh)
    }
}

extension LoomView {
    var isRightToLeftLayout: Bool { userInterfaceLayoutDirection == .rightToLeft }
    public var isLiveResizing: Bool { liveResize.isRunning || inLiveResize || window?.inLiveResize == true }

    func windowChangedInLiveResize() {
        guard window == nil || liveResize.isLeftOver(inLiveResize: inLiveResize, visibleResizeOnly: layoutEngine.visibleResizeOnly) else { return }
        endLiveResizeState(relayout: window != nil)
    }
}

struct LoomSizeChange {
    let forcesUpdate: Bool
    private let passes: Int

    init(keepsLayout: Bool, committed: Bool, passes: Int) {
        forcesUpdate = !keepsLayout || !committed
        self.passes = passes
    }

    func needsUpdate(hasHost: Bool, passes: Int) -> Bool {
        !hasHost || passes == self.passes
    }

    static func repaint(_ wallpapers: [Element]) {
        for wallpaper in wallpapers {
            wallpaper.dirty.insert(.paint)
            wallpaper.uniformPaint = false
            var ancestor: Element? = wallpaper
            while let element = ancestor {
                element.touched = true
                ancestor = element.parent
            }
        }
    }
}
