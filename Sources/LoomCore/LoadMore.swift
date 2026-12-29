import CLoomBridge
import LoomGeometry

extension Element {
    public func leadingScrollOffset(_ x: CGFloat) -> CGFloat {
        loom_scroll_leading(x, furthestScrollOffset, kind == .hscroll, rightToLeft, isPager)
    }

    package var mapsVerticalWheelToStrip: Bool { !style.stripWheel && !style.pager }

    public var mirrorsPlainWheel: Bool { kind == .hscroll && rightToLeft && !isPager }

    public func plainWheelDistance(_ dy: CGFloat) -> CGFloat { mirrorsPlainWheel ? dy : -dy }

    public func passingWheelDistance(_ dy: CGFloat) -> CGFloat? {
        guard kind == .hscroll, style.stripPassesWheel, dy != 0 else { return nil }
        let distance = plainWheelDistance(dy)
        return clampedScrollOffset(scrollOffset.x + distance) == scrollOffset.x ? nil : distance
    }

    public func mapsVerticalWheel(dy: CGFloat, precise: Bool) -> Bool {
        !isPager && (!style.stripWheel || (!precise && passingWheelDistance(dy) != nil))
    }

    public func takesStripWheel(dx: CGFloat, dy: CGFloat, precise: Bool, phaseIsEmpty: Bool = true) -> Bool {
        !style.stripWheel || abs(dx) > abs(dy) || (!precise && phaseIsEmpty && passingWheelDistance(dy) != nil)
    }
}

public struct LoomLoadMore: Equatable {
    public var id: String
    public var threshold: CGFloat
    public var hasMore: Bool
    public var loading: Bool
    public var token: Value

    public static let defaultThreshold: CGFloat = 1500

    public init(id: String, threshold: CGFloat = LoomLoadMore.defaultThreshold, hasMore: Bool = true, loading: Bool = false, token: Value = .null) {
        self.id = id
        self.threshold = threshold
        self.hasMore = hasMore
        self.loading = loading
        self.token = token
    }

    public init?(_ value: Value, fallbackId: String) {
        guard case let .record(r) = value else { return nil }
        if let enabled = r["enabled"], !enabled.isTruthy { return nil }
        id = r["id"]?.asString ?? fallbackId
        threshold = r["threshold"]?.asDouble.map { CGFloat($0) } ?? LoomLoadMore.defaultThreshold
        hasMore = r["hasMore"]?.isTruthy ?? true
        loading = r["loading"]?.isTruthy ?? false
        token = r["token"] ?? .null
    }
}

public final class LoomLoadMoreTracker {
    public init() {}

    public func check(_ runtime: LoomRustSession, scrolled _: Element? = nil, request: (String) -> Void) {
        guard runtime.hasLoadMore, let page = runtime.pageSession,
              var ids = page.handle?.observe([.string("loadMore")]) else { return }
        while let id = ids.text() { request(id) }
    }
}
