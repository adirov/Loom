import CLoomBridge
import LoomBridge
import LoomGeometry
import Foundation

public enum LoomSwipeStart {
    public static func isSideways(dx: Double, dy: Double) -> Bool { dy == 0 && dx != 0 }
}

public struct LoomSwipeSpring {
    public var value: Double = 0, velocity: Double = 0, target: Double = 0
    public var response: Double = 0.5, damping: Double = 1

    public var isAtRest: Bool { abs(value - target) < 0.001 && abs(velocity) < 0.01 }

    public mutating func snap(to value: Double) {
        self.value = value.isFinite ? value : 0; target = self.value
        velocity = 0
    }

    public mutating func advance(by dt: Double) {
        guard dt > 0, dt.isFinite else { return }
        if isAtRest || !(abs(value - target) + abs(velocity) < .infinity) { snap(to: target); return }
        let motion = MetalGlassSpring(response: max(0.01, response), dampingFraction: max(0.01, damping)).evaluate(d0: value - target, v0: velocity, tau: dt)
        (value, velocity) = (target + motion.d, motion.v)
    }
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

    public var edgeZone: Double { width >= 414 ? 90 : (width == 375 ? 75 : 50) }

    public func edgeFraction(velocity: Double) -> Double {
        min(width >= 414 ? 0.75 : 0.8, max(width >= 414 ? 0.5 : 0.66, abs(velocity) / 2500))
    }

    public func resisted(_ distance: Double, inverse: Bool = false) -> Double {
        let exponent = inverse ? 1 / 0.7 : 0.7
        if distance < 0 { return -pow(-distance, exponent) }
        if distance > confirmationDistance { return confirmationDistance + pow(distance - confirmationDistance, exponent) }
        return distance
    }
}

public struct LoomSwipeGeometry {
    public var center: Double, width: Double, scale: Double, opacity: Double

    public static func calculate(reveal: Double, expansion: Double, parameters p: LoomSwipeParameters) -> [LoomSwipeGeometry] {
        (0..<p.count).map { at($0, reveal: reveal, expansion: expansion, parameters: p) }
    }

    public static func at(_ index: Int, reveal: Double, expansion: Double, parameters p: LoomSwipeParameters) -> LoomSwipeGeometry {
        let distance = max(0, reveal)
        let consolidation = p.isDestructive ? 0 : min(1, max(0, expansion))
        do {
            let outside = p.sideInset + p.edgeInset + Double(index) * (p.buttonWidth + p.spacing)
            let end = outside + p.buttonWidth + p.edgeInset
            let start = end - p.buttonWidth + 2 * p.spacing
            var scale = min(1, max(0, (distance - start) / max(1, end - start)))
            var opacity = scale
            var width = p.buttonWidth
            var center = outside + width / 2
            if index == 0 {
                let stretchedWidth = width + max(0, distance - p.openDistance)
                let expandedWidth = max(width, distance - p.sideInset - 2 * p.edgeInset)
                width = stretchedWidth + (expandedWidth - stretchedWidth) * consolidation
                center = p.sideInset + p.edgeInset + width / 2
            }
            if distance > p.openDistance + 0.001 {
                if index == 0 {
                    scale = 1
                    opacity = 1
                } else {
                    center += distance - p.openDistance
                    scale = 1 - consolidation
                    opacity = (1 - min(1, distance / max(1, p.confirmationDistance)) * 0.7) * (1 - consolidation)
                }
            }
            return LoomSwipeGeometry(center: center, width: width, scale: scale, opacity: opacity < 0.01 ? 0 : opacity)
        }
    }
}

public struct LoomSwipeMotion {
    public enum State: Equatable {
        case closed, dragging, settling(open: Bool), open, filling
    }

    fileprivate var driver = loomRustControls ? try? LoomBridgeObject(loom_swipe_open(0)) : nil
    package var object: LoomBridgeObject? { driver }
    init() {}
    init(_ object: LoomBridgeObject) { driver = object }
    private var info: LoomSwipeInfo? { driver.map { loom_swipe_info($0.id) } }
    private mutating func writing() -> UInt64 {
        if !isKnownUniquelyReferenced(&driver) { driver = try? LoomBridgeObject(loom_swipe_open(driver?.id ?? 0)) }
        return driver?.id ?? 0
    }
    private func sample(_ track: UInt8, _ index: Int = 0) -> LoomSwipeSpring {
        let s = loom_swipe_sample(driver?.id ?? 0, index, track)
        return .init(value: s.value, velocity: s.velocity, target: s.target, response: s.response, damping: s.damping)
    }
    private var settings = LoomSwipeParameters(), phase = State.closed, armed = false
    private var row = LoomSwipeSpring(), background = LoomSwipeSpring(response: 0.66, damping: 0.95)
    private var alpha = LoomSwipeSpring(response: 0.66, damping: 0.95), confirmation = LoomSwipeSpring()
    private var sizes: [LoomSwipeSpring] = [], fades: [LoomSwipeSpring] = []
    public var parameters: LoomSwipeParameters {
        get {
            guard let driver else { return settings }
            let p = loom_swipe_parameters(driver.id)
            return .init(width: p.width, buttonWidth: p.button_width, spacing: p.spacing, edgeInset: p.edge, sideInset: p.side, count: p.count, isDestructive: p.destructive, displayScale: p.scale)
        }
        set {
            guard loomRustControls else { settings = newValue; return }
            let p = newValue
            _ = loom_swipe_configure(writing(), .init(width: p.width, button_width: p.buttonWidth, spacing: p.spacing, edge: p.edgeInset, side: p.sideInset, count: p.count, destructive: p.isDestructive, scale: p.displayScale))
        }
    }
    public private(set) var state: State {
        get { info.map { [State.closed, .dragging, .settling(open: false), .settling(open: true), .open, .filling][Int($0.state)] } ?? phase }
        set { phase = newValue }
    }
    public private(set) var isArmed: Bool { get { info?.armed ?? armed } set { armed = newValue } }
    public private(set) var body: LoomSwipeSpring { get { loomRustControls ? sample(0) : row } set { row = newValue } }
    public private(set) var surface: LoomSwipeSpring { get { loomRustControls ? sample(1) : background } set { background = newValue } }
    public private(set) var surfaceOpacity: LoomSwipeSpring { get { loomRustControls ? sample(2) : alpha } set { alpha = newValue } }
    public private(set) var expansion: LoomSwipeSpring { get { loomRustControls ? sample(3) : confirmation } set { confirmation = newValue } }
    public private(set) var scales: [LoomSwipeSpring] { get { info.map { (0..<$0.count).map { sample(4, $0) } } ?? sizes } set { sizes = newValue } }
    public private(set) var opacities: [LoomSwipeSpring] { get { info.map { (0..<$0.count).map { sample(5, $0) } } ?? fades } set { fades = newValue } }
    private var initial = 0.0, confirmationAdjustment = 0.0, gestureOriginAdjustment = 0.0
    private var continuingSpring = false, lastFingerTarget: Double?

    public var isAtRest: Bool {
        if let info { return info.rest }
        return body.isAtRest && surface.isAtRest && surfaceOpacity.isAtRest && expansion.isAtRest && scales.allSatisfy(\.isAtRest) && opacities.allSatisfy(\.isAtRest)
    }
    public var wantsOpen: Bool { info?.open ?? (state == .dragging || body.target > 0) }
    public var isExpanded: Bool { info?.expanded ?? (isArmed || state == .filling) }

    public mutating func configure(_ parameters: LoomSwipeParameters) {
        self.parameters = parameters
        if loomRustControls { return }
        if scales.count != parameters.count {
            scales = Array(repeating: LoomSwipeSpring(response: 0.5, damping: 0.7), count: parameters.count)
            opacities = Array(repeating: LoomSwipeSpring(), count: parameters.count)
        }
        retargetButtons()
    }

    public mutating func begin(highlightAlpha: Double = 0) {
        if loomRustControls { _ = loom_swipe_command(writing(), 0, highlightAlpha, 0, 0, false, false); return }
        let settling: Bool
        if case .settling = state {
            settling = abs(body.value - body.target) > 0.5 || abs(body.velocity) > 5
        } else {
            settling = false
        }
        continuingSpring = settling
        let advance = state == .filling ? 0 : parameters.armedDistance - parameters.confirmationDistance
        let trackingPosition = body.value - advance * expansion.value
        let trackingTarget = body.target - advance * expansion.target
        initial = parameters.resisted(trackingPosition, inverse: true)
        gestureOriginAdjustment = settling ? parameters.resisted(trackingTarget, inverse: true) - initial : 0
        confirmationAdjustment = 0; lastFingerTarget = nil
        isArmed = false; state = .dragging
        surface.target = 1
        if highlightAlpha > surfaceOpacity.value { surfaceOpacity.snap(to: highlightAlpha) }
        surfaceOpacity.target = 1
    }

    public mutating func change(translation: Double, velocity: Double, distanceFromCommitEdge: Double, reduceMotion: Bool = false) {
        if loomRustControls { _ = loom_swipe_command(writing(), 1, translation, velocity, distanceFromCommitEdge, reduceMotion, false); return }
        guard state == .dragging else { return }
        var proposed = initial + translation + gestureOriginAdjustment + confirmationAdjustment
        let confirmation = parameters.confirmationDistance
        var armed = proposed >= confirmation
        if !armed && proposed > confirmation * parameters.edgeFraction(velocity: velocity) && distanceFromCommitEdge < parameters.edgeZone {
            armed = true
            if confirmationAdjustment == 0 {
                confirmationAdjustment = confirmation - proposed
                proposed = confirmation
            }
        }
        isArmed = armed
        if armed && !reduceMotion { continuingSpring = true }
        let fingerTarget = parameters.resisted(proposed)
        let target = fingerTarget + (armed ? parameters.armedDistance - confirmation : 0)
        if (armed || continuingSpring) && !reduceMotion {
            if let lastFingerTarget = lastFingerTarget { body.value += fingerTarget - lastFingerTarget }
            body.target = target
        } else {
            body.snap(to: target)
        }
        lastFingerTarget = fingerTarget
        retargetButtons()
        if reduceMotion { snapToTargets() }
    }

    @discardableResult public mutating func end(translation: Double, velocity: Double, cancelled: Bool, animated: Bool = true) -> Bool {
        if loomRustControls { return loom_swipe_command(writing(), 2, translation, velocity, 0, cancelled, animated) }
        guard state == .dragging else { return false }
        let commit = !cancelled && isArmed
        let open = commit || (abs(velocity) > 50 ? velocity > 50 : initial + translation + gestureOriginAdjustment > parameters.openDistance / 2)
        settle(to: open ? parameters.openDistance : 0, velocity: velocity, animated: animated)
        return commit
    }

    public mutating func settle(to target: Double, velocity: Double, animated: Bool, filling: Bool = false) {
        if loomRustControls { _ = loom_swipe_command(writing(), 3, target, velocity, 0, animated, filling); return }
        state = filling ? .filling : .settling(open: target > 0)
        isArmed = false; continuingSpring = false
        body.target = target
        body.velocity = Self.transferredVelocity(velocity, position: body.value, target: target)
        surface.target = target > 0 ? 1 : 0
        surfaceOpacity.target = surface.target
        retargetButtons()
        if !animated { snapToTargets(); didSettle() }
    }

    public static func transferredVelocity(_ velocity: Double, position: Double, target: Double) -> Double {
        let remaining = target - position
        guard abs(remaining) > 0.000001 else { return 0 }
        return min(100, max(0, velocity / remaining)) * remaining
    }

    private mutating func retargetButtons() {
        expansion.target = isExpanded ? 1 : 0
        for i in scales.indices {
            let g = LoomSwipeGeometry.at(i, reveal: body.target, expansion: expansion.target, parameters: parameters)
            scales[i].target = g.scale
            opacities[i].target = g.opacity
            opacities[i].response = state == .dragging ? 0.25 : 0.5
        }
    }

    public mutating func snapToTargets() {
        if loomRustControls { _ = loom_swipe_command(writing(), 4, 0, 0, 0, false, false); return }
        body.snap(to: body.target); surface.snap(to: surface.target)
        surfaceOpacity.snap(to: surfaceOpacity.target); expansion.snap(to: expansion.target)
        for i in scales.indices {
            scales[i].snap(to: scales[i].target); opacities[i].snap(to: opacities[i].target)
        }
    }

    public mutating func advance(by dt: Double) {
        if loomRustControls { _ = loom_swipe_command(writing(), 5, dt, 0, 0, false, false); return }
        if state != .dragging || isArmed || continuingSpring { body.advance(by: dt) }
        surface.advance(by: dt); surfaceOpacity.advance(by: dt)
        retargetButtons()
        expansion.advance(by: dt)
        for i in scales.indices {
            scales[i].advance(by: dt); opacities[i].advance(by: dt)
        }
        if isAtRest { snapToTargets(); didSettle() }
    }

    private mutating func didSettle() {
        if case let .settling(open) = state { state = open ? .open : .closed }
    }

    public mutating func reset() {
        if loomRustControls { _ = loom_swipe_command(writing(), 6, 0, 0, 0, false, false); return }
        let parameters = self.parameters
        self = Self()
        configure(parameters)
    }
}

public struct LoomSwipeMetrics {
    public var scale: CGFloat, shapeSize: CGSize, slotWidth: CGFloat, titleWidth: CGFloat
    public var iconMaxSide: CGFloat, cornerRadius: CGFloat, expandedIconInset: CGFloat
    public var spacing: CGFloat, edgeInset: CGFloat

    public var titleSpacing: CGFloat { 4 * scale }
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
        guard loomRustControls else { placed = nil; return }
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
        if let placed, let driver = m.driver {
            let h = loom_swipe_header(placed.id, driver.id)
            return (CGFloat(h.offset), h.strip.swipeRect, CGFloat(h.distance), CGFloat(h.opacity))
        }
        let s = scale, value = (CGFloat(m.body.value) * s).rounded() / s, distance = max(0, value)
        let strip = direction > 0 ? CGRect(x: 0, y: 0, width: distance, height: size.height) : CGRect(x: size.width - distance, y: 0, width: distance, height: size.height)
        return (direction * value, strip, distance, CGFloat(min(1, max(0, m.surfaceOpacity.value))))
    }

    public func buttonFrame(_ m: LoomSwipeMotion, _ index: Int, distance: CGFloat) -> LoomSwipeButtonFrame {
        if let placed, let driver = m.driver {
            let b = loom_swipe_button(placed.id, driver.id, index, distance)
            return .init(slot: b.slot.swipeRect, opacity: b.opacity, scale: b.scale, background: b.background.swipeRect, radius: b.radius, icon: b.icon.swipeRect, title: b.title.swipeRect, titleOpacity: b.title_opacity)
        }
        let s = scale
        let isLeft = direction > 0
        let order = isLeft ? index : buttons.count - 1 - index
        guard order < m.parameters.count, order < m.scales.count else {
            return LoomSwipeButtonFrame(slot: .zero, opacity: 0, scale: 0, background: .zero, radius: 0, icon: .zero, title: .zero, titleOpacity: 0)
        }
        let g = LoomSwipeGeometry.at(order, reveal: m.body.value, expansion: m.expansion.value, parameters: m.parameters)
        let isPrimary = order == 0
        let stretched = isPrimary && g.width > Double(metrics.shapeSize.width) + 0.001
        let center = isLeft ? CGFloat(g.center) : distance - CGFloat(g.center)
        let viewWidth = ((stretched ? CGFloat(g.width) : metrics.slotWidth) * s).rounded() / s
        let slot = CGRect(x: ((center - viewWidth / 2) * s).rounded() / s, y: 0, width: viewWidth, height: size.height)
        let expanded = isPrimary ? CGFloat(min(1, max(0, m.expansion.value))) : 0
        return place(buttons[index], slot: slot, isLeft: isLeft, isPrimary: isPrimary, expanded: expanded, stretched: stretched, scale: CGFloat(m.scales[order].value), opacity: CGFloat(m.opacities[order].value))
    }

    public func frame(_ m: LoomSwipeMotion) -> LoomSwipeFrame {
        let h = header(m)
        return LoomSwipeFrame(offset: h.offset, strip: h.strip, buttons: buttons.indices.map { buttonFrame(m, $0, distance: h.distance) }, surfaceOpacity: h.surfaceOpacity)
    }

    private func floorPx(_ v: CGFloat) -> CGFloat { floor(v * scale) / scale }

    private func place(_ b: Button, slot: CGRect, isLeft: Bool, isPrimary: Bool, expanded: CGFloat, stretched: Bool, scale motionScale: CGFloat, opacity motionOpacity: CGFloat) -> LoomSwipeButtonFrame {
        let bounds = CGRect(origin: .zero, size: slot.size)
        let m = metrics, pill = m.shapeSize, titleSize = b.titleSize, inside = b.icon == nil
        let shapeY = inside ? floorPx((bounds.height - pill.height) / 2) : floorPx((bounds.height - (pill.height + m.titleSpacing + titleSize.height)) / 2)
        let shapeX = stretched ? (isLeft ? 0 : bounds.width - pill.width) : floorPx((m.slotWidth - pill.width) / 2)
        let shape = CGRect(x: shapeX, y: shapeY, width: pill.width, height: pill.height)
        let background = stretched ? CGRect(x: 0, y: shapeY, width: bounds.width, height: pill.height) : shape
        let contentScale = max(0.0001, motionScale)
        let contentOpacity = max(0, min(1, motionOpacity))
        let centered = isPrimary ? background.midX : shape.midX
        var iconX = centered
        if isPrimary && expanded > 0 {
            let target = isLeft ? background.maxX - m.cornerRadius : background.minX + m.cornerRadius
            iconX = centered + (target - centered) * expanded
        }
        var icon = CGRect.zero
        if let art = b.icon {
            var fitted = art.size
            let maxSide = max(fitted.width, fitted.height)
            if art.fits, maxSide > m.iconMaxSide {
                let k = m.iconMaxSide / maxSide
                fitted = CGSize(width: floorPx(fitted.width * k), height: floorPx(fitted.height * k))
            }
            icon = CGRect(x: floorPx(iconX - fitted.width / 2), y: floorPx(background.midY - fitted.height / 2) + art.offset,
                          width: fitted.width, height: fitted.height).offsetBy(dx: -background.minX, dy: -background.minY)
        }
        let titleOpacity: CGFloat = isPrimary && !inside ? 1 - expanded : 1
        let title: CGRect
        if inside {
            var titleX = background.midX
            if isPrimary && expanded > 0 {
                let inset = max(m.expandedIconInset, titleSize.width / 2 + m.iconlessTitleExpandedHorizontalPadding)
                let target = isLeft ? background.maxX - inset : background.minX + inset
                titleX = background.midX + (target - background.midX) * expanded
            }
            title = CGRect(x: floorPx(titleX - titleSize.width / 2), y: floorPx(background.midY - titleSize.height / 2), width: titleSize.width, height: titleSize.height)
        } else {
            title = CGRect(x: floorPx(iconX - titleSize.width / 2), y: floorPx(shape.maxY + m.titleSpacing), width: titleSize.width, height: titleSize.height)
        }
        return LoomSwipeButtonFrame(slot: slot, opacity: contentOpacity, scale: contentScale, background: background, radius: m.cornerRadius, icon: icon, title: title, titleOpacity: titleOpacity)
    }
}

public extension LoomSwipeMotion {
    static func playsIcon(scale: Double, opacity: Double, playing: Bool) -> Bool { min(scale, opacity) >= 0.1 || playing && scale > 0.01 }

    func playsIcon(_ index: Int, in layout: LoomSwipeLayout, playing: Bool) -> Bool {
        if let driver, let placed = layout.placed { return loom_swipe_icon(placed.id, driver.id, index, playing) }
        let order = layout.direction > 0 ? index : layout.buttons.count - 1 - index
        return Self.playsIcon(scale: scales[order].value, opacity: opacities[order].value, playing: playing)
    }
}

private extension LoomControlRect {
    var swipeRect: CGRect { CGRect(x: x, y: y, width: width, height: height) }
}
