import Foundation
import LoomCore

public enum LoomSplitState: Int {
    case none = -1
    case single = 0
    case dual = 1
    case triple = 2
    case minimisize = 3
}

public typealias SplitViewState = LoomSplitState

public enum LoomSplitSidebarSide: String {
    case leading
    case trailing
}

public struct LoomSplitProportion: Equatable {
    public var min: CGFloat
    public var max: CGFloat

    public init(min: CGFloat, max: CGFloat) {
        self.min = min
        self.max = max
    }
}

public protocol LoomSplitPane: AnyObject {
    var splitPaneSlot: LoomSplitSlot { get }
    var splitPaneIsLoaded: Bool { get }
    var splitPaneInsets: NSEdgeInsets { get }
    func splitPanePrepare(frame: CGRect)
    func splitPaneSetSlot(leading: CGFloat, trailing: CGFloat)
    func splitPaneSetSlot(leading: CGFloat, trailing: CGFloat, relayout: Bool)
    func splitPaneWillAppear(_ animated: Bool)
    func splitPaneDidAppear(_ animated: Bool)
    func splitPaneWillDisappear(_ animated: Bool)
    func splitPaneDidDisappear(_ animated: Bool)
    func splitPaneSetOverlayMode(_ overlay: Bool)
    func splitPaneDismissOverlay()
}

public extension LoomSplitPane {
    var splitPaneView: LoomPlatformView { splitPaneSlot.view }
    var splitPaneIsLoaded: Bool { true }
    var splitPaneInsets: NSEdgeInsets { NSEdgeInsets() }
    func splitPanePrepare(frame: CGRect) {}
    func splitPaneSetSlot(leading: CGFloat, trailing: CGFloat) {}
    func splitPaneSetSlot(leading: CGFloat, trailing: CGFloat, relayout: Bool) {
        splitPaneSetSlot(leading: leading, trailing: trailing)
    }
    func splitPaneWillAppear(_ animated: Bool) {}
    func splitPaneDidAppear(_ animated: Bool) {}
    func splitPaneWillDisappear(_ animated: Bool) {}
    func splitPaneDidDisappear(_ animated: Bool) {}
    func splitPaneSetOverlayMode(_ overlay: Bool) {}
    func splitPaneDismissOverlay() {}
}

public protocol LoomSplitTrailingOwner: AnyObject {
    var splitOwnerIsCovered: Bool { get }
    var splitOwnerNavigationMinY: CGFloat { get }
    func splitTrailingHost(reservedWidth: CGFloat?) -> LoomView?
}

public final class LoomSplitSlot: LoomHostFramedControl {
    public let view: LoomPlatformView

    public var mountHost: LoomHost { view }

    public init(_ view: LoomPlatformView) {
        self.view = view
    }

    public func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
}

public protocol LoomSplitDelegate: AnyObject {
    func splitViewDidNeedSwapToLayout(state: LoomSplitState)
    func splitViewIsCanMinimisize() -> Bool
    func splitViewShouldResize(at point: CGPoint)
    func splitResizeCursor(at point: CGPoint) -> LoomSplitCursor?
    func splitViewDidEndResize()
}

public extension LoomSplitDelegate {
    func splitViewIsCanMinimisize() -> Bool { false }
    func splitViewShouldResize(at point: CGPoint) {}
    func splitResizeCursor(at point: CGPoint) -> LoomSplitCursor? { nil }
    func splitViewDidEndResize() {}
}
