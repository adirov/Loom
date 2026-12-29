import CLoomBridge
import LoomBridge
import LoomGeometry
import Foundation

public enum LoomSwipeStart {
    public static func isSideways(dx: Double, dy: Double) -> Bool { dy == 0 && dx != 0 }
}

public struct LoomSwipeParameters {
    public var width: Double = 0, buttonWidth: Double = 50, spacing: Double = 10
    public var edgeInset: Double = 10, sideInset: Double = 0
    public var count: Int = 0, isDestructive = false, displayScale: Double = 2

    public init(width: Double = 0, buttonWidth: Double = 50, spacing: Double = 10, edgeInset: Double = 10, sideInset: Double = 0, count: Int = 0, isDestructive: Bool = false, displayScale: Double = 2) {
        (self.width, self.buttonWidth, self.spacing, self.edgeInset) = (width, buttonWidth, spacing, edgeInset)
        (self.sideInset, self.count, self.isDestructive, self.displayScale) = (sideInset, count, isDestructive, displayScale)
    }

    public var openDistance: Double {
        count == 0 ? 0 : sideInset + 2 * edgeInset + Double(count) * buttonWidth + Double(count - 1) * spacing
    }

    public var confirmationDistance: Double {
        let distance = isDestructive ? max(openDistance, width - 29) : min(width, max(openDistance + 20, width * 0.525))
        let scale = max(1, displayScale)
        return (distance * scale).rounded() / scale
    }

    public var armedDistance: Double { isDestructive ? confirmationDistance : max(confirmationDistance, width * 0.75) }
}

public struct LoomSwipeMotion {
    public enum State: Equatable {
        case closed, dragging, settling(open: Bool), open, filling
    }

    fileprivate var driver: LoomBridgeObject?
    package var object: LoomBridgeObject? { driver }
    init() { driver = try? LoomBridgeObject(loom_swipe_open(0)) }
    init(_ object: LoomBridgeObject) { driver = object }
    private var info: LoomSwipeInfo? { driver.map { loom_swipe_info($0.id) } }
    private mutating func writing() -> UInt64 {
        if !isKnownUniquelyReferenced(&driver) { driver = try? LoomBridgeObject(loom_swipe_open(driver?.id ?? 0)) }
        return driver?.id ?? 0
    }
    private func sample(_ track: UInt8, _ index: Int = 0) -> LoomSwipeSpringReading {
        loom_swipe_sample(driver?.id ?? 0, index, track)
    }
    public var parameters: LoomSwipeParameters {
        get {
            guard let driver else { return LoomSwipeParameters() }
            let p = loom_swipe_parameters(driver.id)
            return .init(width: p.width, buttonWidth: p.button_width, spacing: p.spacing, edgeInset: p.edge, sideInset: p.side, count: p.count, isDestructive: p.destructive, displayScale: p.scale)
        }
        set {
            let p = newValue
            _ = loom_swipe_configure(writing(), .init(width: p.width, button_width: p.buttonWidth, spacing: p.spacing, edge: p.edgeInset, side: p.sideInset, count: p.count, destructive: p.isDestructive, scale: p.displayScale))
        }
    }
    public var state: State {
        info.map { [State.closed, .dragging, .settling(open: false), .settling(open: true), .open, .filling][Int($0.state)] } ?? .closed
    }
    public var isArmed: Bool { info?.armed ?? false }
    public var body: LoomSwipeSpringReading { sample(0) }
    public var expansion: LoomSwipeSpringReading { sample(3) }
    public var scales: [LoomSwipeSpringReading] { info.map { (0..<$0.count).map { sample(4, $0) } } ?? [] }
    public var opacities: [LoomSwipeSpringReading] { info.map { (0..<$0.count).map { sample(5, $0) } } ?? [] }

    public var isAtRest: Bool {
        guard let driver else { return true }
        return loom_swipe_info(driver.id).rest
    }
    public var wantsOpen: Bool { info?.open ?? false }

    public mutating func configure(_ parameters: LoomSwipeParameters) {
        self.parameters = parameters
    }

    public mutating func begin(highlightAlpha: Double = 0) {
        _ = loom_swipe_command(writing(), 0, highlightAlpha, 0, 0, false, false)
    }

    public mutating func change(translation: Double, velocity: Double, distanceFromCommitEdge: Double, reduceMotion: Bool = false) {
        _ = loom_swipe_command(writing(), 1, translation, velocity, distanceFromCommitEdge, reduceMotion, false)
    }

    @discardableResult public mutating func end(translation: Double, velocity: Double, cancelled: Bool, animated: Bool = true) -> Bool {
        loom_swipe_command(writing(), 2, translation, velocity, 0, cancelled, animated)
    }

    public mutating func settle(to target: Double, velocity: Double, animated: Bool, filling: Bool = false) {
        _ = loom_swipe_command(writing(), 3, target, velocity, 0, animated, filling)
    }

    public mutating func snapToTargets() {
        _ = loom_swipe_command(writing(), 4, 0, 0, 0, false, false)
    }

    public mutating func advance(by dt: Double) {
        _ = loom_swipe_command(writing(), 5, dt, 0, 0, false, false)
    }

    public mutating func reset() {
        _ = loom_swipe_command(writing(), 6, 0, 0, 0, false, false)
    }
}

public struct LoomSwipeMetrics {
    public var scale: CGFloat, shapeSize: CGSize, slotWidth: CGFloat, titleWidth: CGFloat
    public var iconMaxSide: CGFloat, cornerRadius: CGFloat, expandedIconInset: CGFloat
    public var spacing: CGFloat, edgeInset: CGFloat

    public var titleGap: CGFloat { 6 * scale }
    public var iconlessTitleExpandedHorizontalPadding: CGFloat { 8 * scale }

    public static func metrics(for height: CGFloat, hasVisualIcons: Bool, scale: CGFloat, titleLineHeight: CGFloat) -> LoomSwipeMetrics {
        let side = 50 * scale
        if height < side + 4 * scale + titleLineHeight || !hasVisualIcons {
            return LoomSwipeMetrics(scale: scale, shapeSize: CGSize(width: 60 * scale, height: 32 * scale), slotWidth: 70 * scale, titleWidth: 70 * scale, iconMaxSide: 24 * scale, cornerRadius: 16 * scale, expandedIconInset: 16 * scale, spacing: 10 * scale, edgeInset: 10 * scale)
        }
        return LoomSwipeMetrics(scale: scale, shapeSize: CGSize(width: side, height: side), slotWidth: 60 * scale, titleWidth: 60 * scale, iconMaxSide: 40 * scale, cornerRadius: 25 * scale, expandedIconInset: 20 * scale, spacing: 10 * scale, edgeInset: 10 * scale)
    }

    public static func fitting(height: CGFloat, buttons: [LoomSwipeLayout.Button], pills: Bool, titleLineHeight: CGFloat) -> LoomSwipeMetrics {
        let hasIcons = buttons.contains { $0.icon != nil }
        let base = metrics(for: height, hasVisualIcons: hasIcons, scale: 0.8, titleLineHeight: titleLineHeight)
        return hasIcons && !pills
            ? base.withTitleWidths(buttons.map(\.titleSize.width))
            : base.withGroupTitleWidth(buttons.reduce(0) { max($0, $1.titleSize.width + ($1.icon == nil ? 8 * 0.8 : 0)) })
    }

    public func withTitleWidths(_ widths: [CGFloat]) -> LoomSwipeMetrics {
        guard let first = widths.first, let last = widths.last else { return self }
        var stride = shapeSize.width + spacing
        for i in 0 ..< widths.count - 1 { stride = max(stride, ceil((widths[i] + widths[i + 1]) / 2 + titleGap)) }
        var r = self
        r.spacing = stride - shapeSize.width
        r.edgeInset = max(edgeInset, ceil((max(first, last) - shapeSize.width) / 2 + titleGap / 2))
        return r
    }

    public func withGroupTitleWidth(_ maxTitleWidth: CGFloat) -> LoomSwipeMetrics {
        if maxTitleWidth <= shapeSize.width - iconlessTitleExpandedHorizontalPadding { return self }
        let w = ceil(maxTitleWidth + iconlessTitleExpandedHorizontalPadding)
        var r = self
        r.slotWidth = w + (slotWidth - shapeSize.width)
        r.titleWidth = max(titleWidth, w - iconlessTitleExpandedHorizontalPadding)
        r.shapeSize = CGSize(width: w, height: shapeSize.height)
        return r
    }
}

public struct LoomSwipeButtonFrame {
    public var slot: CGRect, opacity: CGFloat, scale: CGFloat
    public var background: CGRect, radius: CGFloat
    public var icon: CGRect, title: CGRect, titleOpacity: CGFloat
}

public struct LoomSwipeFrame {
    public var offset: CGFloat, strip: CGRect
    public var buttons: [LoomSwipeButtonFrame], surfaceOpacity: CGFloat
}

public struct LoomSwipeLayout {
    public typealias Header = (offset: CGFloat, strip: CGRect, distance: CGFloat, surfaceOpacity: CGFloat)

    public struct Icon {
        public var size: CGSize, offset: CGFloat, fits: Bool

        public init(size: CGSize, offset: CGFloat = 0, fits: Bool = true) {
            (self.size, self.offset, self.fits) = (size, offset, fits)
        }
    }

    public struct Button {
        public var titleSize: CGSize, icon: Icon?

        public init(titleSize: CGSize, icon: Icon?) {
            (self.titleSize, self.icon) = (titleSize, icon)
        }
    }

    public let metrics: LoomSwipeMetrics, buttons: [Button], direction: CGFloat, size: CGSize, scale: CGFloat
    fileprivate let placed: LoomBridgeObject?

    public init(metrics: LoomSwipeMetrics, buttons: [Button], direction: CGFloat, size: CGSize, scale: CGFloat) {
        (self.metrics, self.buttons, self.direction, self.size, self.scale) = (metrics, buttons, direction, size, scale)
        let m = metrics, p = LoomSwipePlacement(scale: m.scale, shape_w: m.shapeSize.width, shape_h: m.shapeSize.height, slot: m.slotWidth, title: m.titleWidth,
            icon: m.iconMaxSide, radius: m.cornerRadius, expansion: m.expandedIconInset, spacing: m.spacing, edge: m.edgeInset, direction: direction, width: size.width, height: size.height, pixels: scale)
        let labels = buttons.map { b in LoomSwipeLabel(title_w: b.titleSize.width, title_h: b.titleSize.height, icon_w: Double(b.icon?.size.width ?? 0), icon_h: Double(b.icon?.size.height ?? 0),
            offset: Double(b.icon?.offset ?? 0), icon: b.icon == nil ? 0 : 1, fits: b.icon?.fits == true ? 1 : 0) }
        placed = try? LoomBridgeObject(loom_swipe_layout(p, labels, labels.count))
    }

    public func parameters(isDestructive: Bool) -> LoomSwipeParameters {
        LoomSwipeParameters(width: Double(size.width), buttonWidth: Double(metrics.shapeSize.width), spacing: Double(metrics.spacing), edgeInset: Double(metrics.edgeInset), sideInset: 0, count: buttons.count, isDestructive: isDestructive, displayScale: Double(scale))
    }

    public func header(_ m: LoomSwipeMotion) -> Header {
        let h = loom_swipe_header(placed?.id ?? 0, m.driver?.id ?? 0)
        return (CGFloat(h.offset), h.strip.swipeRect, CGFloat(h.distance), CGFloat(h.opacity))
    }

    public func buttonFrame(_ m: LoomSwipeMotion, _ index: Int, distance: CGFloat) -> LoomSwipeButtonFrame {
        let b = loom_swipe_button(placed?.id ?? 0, m.driver?.id ?? 0, index, distance)
        return .init(slot: b.slot.swipeRect, opacity: b.opacity, scale: b.scale, background: b.background.swipeRect,
                     radius: b.radius, icon: b.icon.swipeRect, title: b.title.swipeRect, titleOpacity: b.title_opacity)
    }

    public func frame(_ m: LoomSwipeMotion) -> LoomSwipeFrame {
        let h = header(m)
        return LoomSwipeFrame(offset: h.offset, strip: h.strip, buttons: buttons.indices.map { buttonFrame(m, $0, distance: h.distance) }, surfaceOpacity: h.surfaceOpacity)
    }
}

public extension LoomSwipeMotion {
    func playsIcon(_ index: Int, in layout: LoomSwipeLayout, playing: Bool) -> Bool {
        loom_swipe_icon(layout.placed?.id ?? 0, driver?.id ?? 0, index, playing)
    }
}

private extension LoomControlRect {
    var swipeRect: CGRect { CGRect(x: x, y: y, width: width, height: height) }
}
