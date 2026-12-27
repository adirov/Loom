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

    public var overscroll: CGFloat { loomRustControls ? loom_scroll_elastic(scrollPosition, furthestScrollOffset) : scrollPosition - clampedScrollOffset(scrollPosition) }

    public var furthestScrollOffset: CGFloat { kind == .hscroll ? LoomScrollNavigationPlan.maxOffset(contentHeight: contentSize.width, viewportHeight: frame.width) : maxScrollOffset }

    public var scrolledFraction: Double {
        if loomRustControls { return loom_scroll_ratio(viewport(scrollPosition)) }
        let furthest = furthestScrollOffset
        return furthest > 0 ? Double(scrollPosition / furthest) : 0
    }

    public var scrolledPercent: Double { loomRustControls ? loom_scroll_fraction(viewport(scrollPosition)) : min(100, max(0, (scrolledFraction * 100).rounded())) }

    public var isScrollArea: Bool { loomRustControls ? loom_scroll_area(kind.isScroll, isPager, furthestScrollOffset) : kind.isScroll && !isPager && furthestScrollOffset > 0 }

    public var pageLength: CGFloat { loomRustControls ? loom_scroll_page_length(viewport(0)) : kind == .hscroll ? max(1, frame.width - 24) : pageDistance }

    public var pagePercent: Double {
        if loomRustControls { return loom_scroll_page_percent(viewport(0)) }
        let furthest = furthestScrollOffset
        return furthest > 0 ? min(100, Double(pageLength / furthest) * 100) : 100
    }

    public func scrollOffset(turning page: LoomScrollPage, from offset: CGFloat? = nil) -> CGFloat? {
        if loomRustControls {
            let target = loom_scroll_turn(viewport(offset ?? scrollPosition), page.rawValue)
            return target.isNaN ? nil : CGFloat(target)
        }
        guard page.isHorizontal == (kind == .hscroll) else { return nil }
        return (offset ?? scrollPosition) + (page == .left || page == .up ? -pageLength : pageLength)
    }

    public func scrollOffset(atPercent percent: Double) -> CGFloat {
        if loomRustControls { return loom_scroll_at_percent(viewport(scrollPosition), percent) }
        guard percent.isFinite else { return scrollPosition }
        return furthestScrollOffset * CGFloat(min(100, max(0, percent)) / 100)
    }

    public func clampedScrollOffset(_ offset: CGFloat) -> CGFloat { loomRustControls ? loom_scroll_clamped(offset, furthestScrollOffset) : min(furthestScrollOffset, max(0, offset)) }

    public var isAtBottom: Bool { loomRustControls ? loom_scroll_bottom(scrollOffset.y, maxScrollOffset) : scrollOffset.y >= maxScrollOffset - LoomScrollNavigationPlan.settleTolerance }

    public func settleScroll(at offset: CGFloat) {
        scrollPosition = offset
        if loomRustControls {
            let bottom = loom_scroll_settle(viewport(offset))
            if bottom >= 0 { sticksToBottom = bottom != 0 }
        } else if kind != .hscroll { sticksToBottom = isAtBottom }
    }

    public func moveScroll(by distance: CGFloat) -> Bool {
        let current = scrollPosition
        let offset: CGFloat = loomRustControls ? CGFloat(loom_scroll_move(viewport(current), distance)) : clampedScrollOffset(current + distance)
        guard loomRustControls ? !offset.isNaN : offset != current else { return false }
        settleScroll(at: offset)
        return true
    }
}
