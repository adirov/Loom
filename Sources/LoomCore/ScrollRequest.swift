import CLoomBridge
import LoomGeometry

public struct LoomScrollRequest: Equatable, Sendable {
    public enum Target: Equatable, Sendable {
        case anchor(String, offset: CGFloat), reveal(gap: CGFloat), offset(CGFloat), by(CGFloat)
    }

    public let id: String, target: Target, animated: Bool

    public init(id: String, target: Target, animated: Bool) {
        (self.id, self.target, self.animated) = (id, target, animated)
    }

    public static let actions: [String: ([Value]) -> LoomScrollRequest?] = [
        "scroll.to": parseScrollTo,
        "scroll.by": parseScrollBy,
        "scroll.toOffset": parseScrollToOffset,
        "scroll.reveal": parseScrollReveal
    ]

    public static func parseScrollTo(_ args: [Value]) -> LoomScrollRequest? {
        guard let id = args.first?.asString else { return nil }
        let anchor = args.count > 1 ? args[1].asString ?? "" : ""
        let animated = args.count > 2 ? args[2].isTruthy : true
        let offset = args.count > 3 ? args[3].asDouble ?? 0 : 0
        return LoomScrollRequest(id: id, target: .anchor(anchor, offset: offset.isFinite ? CGFloat(offset) : 0), animated: animated)
    }

    public static func parseScrollBy(_ args: [Value]) -> LoomScrollRequest? {
        guard let id = args.first?.asString else { return nil }
        guard args.count > 1, let delta = args[1].asDouble, delta.isFinite else { return nil }
        let animated = args.count > 2 ? args[2].isTruthy : true
        return LoomScrollRequest(id: id, target: .by(CGFloat(delta)), animated: animated)
    }

    public static func parseScrollToOffset(_ args: [Value]) -> LoomScrollRequest? {
        guard let id = args.first?.asString else { return nil }
        guard args.count > 1, let offset = args[1].asDouble, offset.isFinite else { return nil }
        let animated = args.count > 2 ? args[2].isTruthy : true
        return LoomScrollRequest(id: id, target: .offset(CGFloat(offset)), animated: animated)
    }

    public static func parseScrollReveal(_ args: [Value]) -> LoomScrollRequest? {
        guard let id = args.first?.asString else { return nil }
        let gap = args.count > 1 ? args[1].asDouble ?? 0 : 0
        let animated = args.count > 2 ? args[2].isTruthy : true
        return LoomScrollRequest(id: id, target: .reveal(gap: gap.isFinite ? CGFloat(gap) : 0), animated: animated)
    }
}

extension LoomControlRect {
    package init(_ rect: CGRect) { self.init(x: rect.minX, y: rect.minY, width: rect.width, height: rect.height) }
}

public enum LoomScrollTargeting {
    private static func code(_ anchor: String) -> UInt32 { loom_scroll_anchor(Array(anchor.utf8.prefix(9)), anchor.utf8.prefix(9).count) }

    public static func clampedOffset(_ offset: CGFloat, contentLength: CGFloat, viewportLength: CGFloat) -> CGFloat {
        loomRustControls ? loom_scroll_offset(offset, contentLength, viewportLength) : min(max(0, offset), max(0, contentLength - viewportLength))
    }

    public static func isEndAnchor(_ anchor: String) -> Bool {
        if loomRustControls { return code(anchor) == 3 }
        switch anchor {
        case "bottom", "trailing", "end": return true
        default: return false
        }
    }

    public static func revealRowOffset(rowFrame: CGRect, viewportFrame: CGRect, scrollOffsetY: CGFloat, insetTop: CGFloat, insetBottom: CGFloat, gap: CGFloat) -> CGFloat? {
        if loomRustControls {
            let y = loom_scroll_reveal(.init(rowFrame), .init(viewportFrame), scrollOffsetY, insetTop, insetBottom, gap)
            return y.isNaN ? nil : y
        }
        if rowFrame.minY >= viewportFrame.minY + insetTop,
           rowFrame.maxY <= viewportFrame.maxY - insetBottom {
            return nil
        }
        return rowFrame.minY - viewportFrame.minY + scrollOffsetY - insetTop - gap
    }

    public static func elementTargetOffset(elementFrame: CGRect, viewportFrame: CGRect, scrollOffset: CGPoint, viewportSize: CGSize,
                                           insetTop: CGFloat, insetBottom: CGFloat, horizontal: Bool, rightToLeft: Bool, isPager: Bool,
                                           anchor: String, offset: CGFloat) -> CGFloat? {
        if loomRustControls {
            let content = LoomControlRect(x: scrollOffset.x, y: scrollOffset.y, width: viewportSize.width, height: viewportSize.height)
            let value = loom_scroll_target(.init(elementFrame), .init(viewportFrame), content, insetTop, insetBottom, horizontal, rightToLeft, isPager, code(anchor), offset)
            return value.isNaN ? nil : value
        }
        let start = horizontal
            ? elementFrame.minX - viewportFrame.minX + scrollOffset.x
            : elementFrame.minY - viewportFrame.minY + scrollOffset.y - insetTop
        let length = horizontal ? elementFrame.width : elementFrame.height
        let visible = horizontal ? viewportSize.width : viewportSize.height - insetTop - insetBottom
        let current = horizontal ? scrollOffset.x : scrollOffset.y
        let mirrored = horizontal && rightToLeft && !isPager
        let target: CGFloat
        switch anchor {
        case "top", "leading", "start": target = mirrored ? start + length - visible : start
        case "center": target = start - (visible - length) / 2
        case "bottom", "trailing", "end": target = mirrored ? start : start + length - visible
        default:
            if mirrored && length > visible { target = start + length - visible }
            else if start < current { target = start }
            else if start + length > current + visible { target = min(start, start + length - visible) }
            else { return nil }
        }
        return target + (mirrored ? -offset : offset)
    }
}
