import CLoomBridge
import LoomGeometry

public enum LoomScrollPage: UInt8, Sendable {
    case left, right, up, down

    public var isHorizontal: Bool { self == .left || self == .right }
}

extension Element {
    private func viewport(_ value: CGFloat) -> LoomScrollViewport {
        .init(value: value, limit: furthestScrollOffset, length: kind == .hscroll ? frame.width : frame.height,
              leading: contentInsetTop, trailing: contentInsetBottom, horizontal: kind == .hscroll)
    }
    public var scrollPosition: CGFloat {
        get { kind == .hscroll ? scrollOffset.x : scrollOffset.y }
        set { if kind == .hscroll { scrollOffset.x = newValue } else { scrollOffset.y = newValue } }
    }

    public var overscroll: CGFloat { loom_scroll_elastic(scrollPosition, furthestScrollOffset) }

    public var furthestScrollOffset: CGFloat { kind == .hscroll ? LoomScrollNavigationPlan.maxOffset(contentHeight: contentSize.width, viewportHeight: frame.width) : maxScrollOffset }

    public var scrolledFraction: Double {
        loom_scroll_ratio(viewport(scrollPosition))
    }

    public var scrolledPercent: Double { loom_scroll_fraction(viewport(scrollPosition)) }

    public var isScrollArea: Bool { loom_scroll_area(kind.isScroll, isPager, furthestScrollOffset) }

    public var pageLength: CGFloat { loom_scroll_page_length(viewport(0)) }

    public var pagePercent: Double {
        loom_scroll_page_percent(viewport(0))
    }

    public func scrollOffset(turning page: LoomScrollPage, from offset: CGFloat? = nil) -> CGFloat? {
        let target = loom_scroll_turn(viewport(offset ?? scrollPosition), page.rawValue)
        return target.isNaN ? nil : CGFloat(target)
    }

    public func scrollOffset(atPercent percent: Double) -> CGFloat {
        loom_scroll_at_percent(viewport(scrollPosition), percent)
    }

    public func clampedScrollOffset(_ offset: CGFloat) -> CGFloat { loom_scroll_clamped(offset, furthestScrollOffset) }

    public var isAtBottom: Bool { loom_scroll_bottom(scrollOffset.y, maxScrollOffset) }

    public func settleScroll(at offset: CGFloat) {
        scrollPosition = offset
        let bottom = loom_scroll_settle(viewport(offset))
        if bottom >= 0 { sticksToBottom = bottom != 0 }
    }

    public func moveScroll(by distance: CGFloat) -> Bool {
        let current = scrollPosition
        let offset: CGFloat = CGFloat(loom_scroll_move(viewport(current), distance))
        guard !offset.isNaN else { return false }
        settleScroll(at: offset)
        return true
    }
}
