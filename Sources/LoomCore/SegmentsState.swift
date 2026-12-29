import Foundation

public enum LoomSegmentsTransition: Equatable {
    case immediate
    case easeOut(TimeInterval)
    case spring(TimeInterval)
}

public struct LoomCompactSegmentStyle: Equatable {
    public let height: CGFloat
    public let fontSize: CGFloat
    public let minimumSlotWidth: CGFloat
    public let titleInset: CGFloat
    public let selectionInset: CGFloat
    public let springDuration: TimeInterval
    public let track: ColorRef
    public let selection: ColorRef
    public let inactiveText: ColorRef
    public let rightToLeft: Bool

    public init(height: CGFloat, fontSize: CGFloat, minimumSlotWidth: CGFloat, titleInset: CGFloat,
                selectionInset: CGFloat, springDuration: TimeInterval, track: ColorRef, selection: ColorRef, inactiveText: ColorRef,
                rightToLeft: Bool = false) {
        self.height = height
        self.fontSize = fontSize
        self.minimumSlotWidth = minimumSlotWidth
        self.titleInset = titleInset
        self.selectionInset = selectionInset
        self.springDuration = springDuration
        self.track = track
        self.selection = selection
        self.inactiveText = inactiveText
        self.rightToLeft = rightToLeft
    }

    public func slotWidths(_ labelSizes: [CGSize]) -> [CGFloat] {
        labelSizes.map { max(minimumSlotWidth, ceil($0.width) + titleInset * 2) }
    }
}

public struct LoomSegmentsLayout {
    public var bounds: CGRect = .zero
    public var labelSizes: [CGSize] = []
    public var compact = false
    public var compactStyle: LoomCompactSegmentStyle?
    public var overlapping = false
    public var elementRightToLeft = false
    public var fillsHeight = false

    public init() {}

    public init(bounds: CGRect, labelSizes: [CGSize] = [], style: ElementStyle, rightToLeft: Bool,
                compactStyle: LoomCompactSegmentStyle? = nil, fillsHeight: Bool = false) {
        self.bounds = bounds
        self.labelSizes = labelSizes
        compact = style.compact
        self.compactStyle = compactStyle
        overlapping = style.overlapping
        elementRightToLeft = rightToLeft
        self.fillsHeight = fillsHeight
    }

    public var controlHeight: CGFloat {
        if fillsHeight { return bounds.height }
        let natural = compactStyle?.height ?? (compact ? LoomSegmentsGeometry.compactHeight : LoomSegmentsGeometry.height)
        return bounds.height > 0 ? min(natural, bounds.height) : natural
    }
    public var selectionInset: CGFloat { compactStyle?.selectionInset ?? LoomSegmentsGeometry.lensInset }
    public var slotInset: CGFloat { compactStyle == nil ? LoomSegmentsGeometry.lensInset : 0 }
    public var availableWidth: CGFloat { max(0, bounds.width - slotInset * 2) }
    public var springDuration: TimeInterval { compactStyle?.springDuration ?? 0.4 }
    public var rightToLeft: Bool { elementRightToLeft || compactStyle?.rightToLeft == true }

    public var slotWidths: [CGFloat] {
        if let compactStyle { return compactStyle.slotWidths(labelSizes) }
        let itemWidths = labelSizes.map { $0.width + LoomSegmentsGeometry.itemInset * 2 }
        return LoomSegmentsGeometry.slotWidths(itemWidths: itemWidths, availableWidth: availableWidth,
                                               paddingAllowance: LoomSegmentsGeometry.lensInset * 2) ?? itemWidths
    }

    public var maximumScrollOffset: CGFloat { overlapping ? 0 : max(0, slotWidths.reduce(0, +) - availableWidth) }

    public func slots(scrollOffset: CGFloat) -> [CGRect] {
        if overlapping {
            let frames = LoomSegmentsGeometry.overlappingFrames(labelWidths: labelSizes.map(\.width), height: controlHeight)
            return rightToLeft ? frames.map { CGRect(x: bounds.width - $0.maxX, y: $0.minY, width: $0.width, height: $0.height) } : frames
        }
        var x = slotInset - scrollOffset
        return slotWidths.map { width in
            let leading = rightToLeft ? bounds.width - x - width : x
            let slot = CGRect(x: leading, y: slotInset, width: width, height: controlHeight - slotInset * 2)
            x += width
            return slot
        }
    }

    public func pillFrame(at position: CGFloat, slots: [CGRect]) -> CGRect {
        let frame = LoomSegmentsGeometry.selectionFrame(at: position, slots: slots)
        return overlapping || compactStyle != nil ? frame.insetBy(dx: selectionInset, dy: selectionInset) : frame
    }

    public func labelFrame(size: CGSize, slot: CGRect, scale: CGFloat) -> CGRect {
        let scale = compactStyle == nil ? scale : 1
        return CGRect(x: slot.minX + Self.floor((slot.width - size.width) / 2, scale: scale),
                      y: Self.floor((bounds.height - size.height) / 2, scale: scale), width: size.width, height: size.height)
    }

    public func textFrame(size: CGSize, label: CGSize, scale: CGFloat) -> CGRect {
        CGRect(x: rightToLeft ? label.width - size.width : 0, y: Self.floor((label.height - size.height) / 2, scale: scale),
               width: size.width, height: size.height)
    }

    public func iconFrame(at index: Int, textWidth: CGFloat, label: CGSize, scale: CGFloat) -> CGRect {
        let side = LoomSegmentsGeometry.iconSize
        let x = LoomSegmentsGeometry.iconX(textWidth: textWidth, index: index)
        return CGRect(x: rightToLeft ? label.width - x - side : x, y: Self.floor((label.height - side) / 2, scale: scale),
                      width: side, height: side)
    }

    public func pressedSlot(at p: CGPoint, slots: [CGRect]) -> Int? {
        guard !slots.isEmpty else { return nil }
        if compactStyle != nil { return LoomSegmentsGeometry.slot(at: p.x, frames: slots) }
        if overlapping, let nearest = LoomSegmentsGeometry.nearestSlot(to: p.x, frames: slots) { return nearest }
        let mirrored = rightToLeft
        return slots.firstIndex { mirrored ? p.x >= $0.minX : p.x < $0.maxX } ?? slots.count - 1
    }

    private static func floor(_ value: CGFloat, scale: CGFloat) -> CGFloat {
        let s = max(1, scale)
        return (value * s).rounded(.down) / s
    }
}

public struct LoomSegmentsState {
    public enum Change: Equatable {
        case none
        case layout(LoomSegmentsTransition)
        case selection(CGFloat, animated: Bool)
    }

    public struct Pick: Equatable {
        public let index: Int
        public let changed: Bool

        public init(index: Int, changed: Bool) { (self.index, self.changed) = (index, changed) }
    }

    public struct Movement: Equatable {
        public let transition: LoomSegmentsTransition
        public let fadesLabels: Bool

        public init(transition: LoomSegmentsTransition, fadesLabels: Bool) { (self.transition, self.fadesLabels) = (transition, fadesLabels) }
    }

    private struct Tracking {
        let start: CGPoint
        let pressedIndex: Int
        let startOffset: CGFloat
        let canScroll: Bool
        let slots: [CGRect]
        var position: CGFloat
        var moved = false
    }

    public static let dragThreshold: CGFloat = 2
    public static let compactReach: CGFloat = 24

    public var layout = LoomSegmentsLayout()
    private var choice = LoomSegmentSelection()
    private var options: Value = .null
    public var lifted = false
    public private(set) var scrollOffset: CGFloat = 0
    public private(set) var position: CGFloat?
    public private(set) var highlighted: Int?
    private var settlesAt: TimeInterval = 0
    private var viewportWidth: CGFloat = -1
    private var tracking: Tracking?

    public var selectedIndex: Int? {
        get { choice.index }
        set { choice.index = newValue }
    }
    public var isTracking: Bool { tracking != nil }
    public var slots: [CGRect] { layout.slots(scrollOffset: scrollOffset) }

    public mutating func reset() {
        self = LoomSegmentsState(layout: layout, highlighted: highlighted)
    }

    public init() {}

    private init(layout: LoomSegmentsLayout, highlighted: Int?) {
        self.layout = layout
        self.highlighted = highlighted
    }

    public mutating func request(_ id: String?) {
        choice.requestedID = id
    }

    public func isSelected(id: String, index: Int) -> Bool {
        choice.isSelected(id: id, at: index)
    }

    public mutating func follow(_ steps: Value, overlapping: Bool, index: Int?, count: Int) -> (restarts: Bool, change: Change) {
        let next = overlapping ? steps : .null
        defer { options = next }
        if options != next || overlapping && isTracking && selectedIndex != index {
            choice.requestedID = nil
            return (true, cancel())
        }
        guard isTracking, count < layout.labelSizes.count else { return (false, .none) }
        choice.followedPosition = nil
        return (false, cancel())
    }

    public mutating func apply(index: Int?, position next: Double?, count: Int, resets: Bool, clears: Bool = false) -> Change {
        guard tracking == nil else {
            if index != nil || clears { selectedIndex = index }
            return .layout(.immediate)
        }
        switch choice.update(to: index, position: next, shown: position, count: count, overlapping: layout.overlapping || clears, contentChanged: resets) {
        case .keep:
            return .layout(.immediate)
        case .clear:
            position = nil
            return .layout(.immediate)
        case let .move(target, animated):
            reveal(at: target)
            return .selection(target, animated: animated)
        }
    }

    public mutating func reveal(at position: CGFloat) {
        guard !layout.overlapping else { return }
        let slots = slots
        guard !slots.isEmpty else { return }
        let slot = LoomSegmentsGeometry.selectionFrame(at: position, slots: slots)
        let width = layout.bounds.width, inset = layout.slotInset
        let leading = layout.rightToLeft ? width - slot.maxX : slot.minX
        if leading < inset || slot.width > layout.availableWidth {
            scrollOffset += leading - inset
        } else if leading + slot.width > width - inset {
            scrollOffset += leading + slot.width - width + inset
        }
    }

    public mutating func scroll(to offset: CGFloat) -> Change {
        let offset = min(max(0, offset), layout.maximumScrollOffset)
        guard scrollOffset != offset else { return .none }
        scrollOffset = offset
        return .layout(.immediate)
    }

    public mutating func wheel(deltaX: CGFloat, deltaY: CGFloat, shift: Bool) -> Change? {
        let delta = shift && deltaX == 0 ? deltaY : deltaX
        guard layout.maximumScrollOffset > 0, delta != 0, abs(delta) >= abs(deltaY) else { return nil }
        return scroll(to: scrollOffset - delta * (layout.rightToLeft ? -1 : 1))
    }

    public mutating func fitViewport() -> CGFloat {
        if viewportWidth != layout.bounds.width, let selectedIndex, layout.labelSizes.indices.contains(selectedIndex) {
            reveal(at: CGFloat(selectedIndex))
        }
        viewportWidth = layout.bounds.width
        let maximum = layout.maximumScrollOffset
        scrollOffset = min(max(0, scrollOffset), maximum)
        return maximum
    }

    public mutating func select(_ position: CGFloat, animated: Bool, now: TimeInterval, reduceMotion: @autoclosure () -> Bool) -> Movement {
        let compact = layout.compactStyle != nil
        let springs = animated && ((!layout.overlapping && !compact) || !reduceMotion())
        let transition: LoomSegmentsTransition
        if springs {
            settlesAt = now + layout.springDuration
            transition = .spring(layout.springDuration)
        } else if compact, tracking?.moved == true, settlesAt > now, !reduceMotion() {
            transition = .easeOut(0.1)
        } else {
            transition = .immediate
        }
        self.position = position
        return Movement(transition: transition, fadesLabels: springs || tracking?.moved == true)
    }

    public func keepsSettling(now: TimeInterval) -> Bool {
        layout.compactStyle != nil && settlesAt > now
    }

    public mutating func highlight() -> (previous: Int?, current: Int?)? {
        guard layout.compactStyle != nil else { return nil }
        let index = position.flatMap { Int(exactly: $0.rounded()) }
        guard highlighted != index else { return nil }
        defer { highlighted = index }
        return (highlighted, index)
    }

    public mutating func press(at p: CGPoint) -> Bool {
        let slots = slots
        guard let index = layout.pressedSlot(at: p, slots: slots) else { return false }
        tracking = Tracking(start: p, pressedIndex: index, startOffset: scrollOffset, canScroll: layout.maximumScrollOffset > 0,
                            slots: slots, position: CGFloat(index))
        return true
    }

    public mutating func lift(permitted: Bool) -> Change {
        guard let tracking else { return .none }
        lifted = !tracking.canScroll && permitted
        guard !tracking.canScroll, tracking.pressedIndex != selectedIndex || lifted else { return .none }
        return .selection(CGFloat(tracking.pressedIndex), animated: true)
    }

    public mutating func drag(to p: CGPoint) -> Change {
        guard var t = tracking else { return .none }
        let outside = layout.compactStyle != nil && !reaches(p)
        t.moved = t.moved || abs(p.x - t.start.x) > Self.dragThreshold || outside
        defer { tracking = t }
        if outside, !t.canScroll {
            let previous = t.position
            if let selectedIndex { t.position = CGFloat(selectedIndex) }
            return t.position == previous ? .none : .selection(t.position, animated: true)
        }
        guard t.moved else { return .none }
        if t.canScroll {
            return scroll(to: t.startOffset + (t.start.x - p.x) * (layout.rightToLeft ? -1 : 1))
        }
        t.position = LoomSegmentsGeometry.position(forCenterX: t.slots[t.pressedIndex].midX + p.x - t.start.x, slots: t.slots)
        return .selection(t.position, animated: false)
    }

    public mutating func release(at p: CGPoint) -> (pick: Pick?, change: Change) {
        guard let t = tracking else { return (nil, .none) }
        tracking = nil
        if t.canScroll && t.moved { return (nil, .none) }
        lifted = false
        guard let index = Int(exactly: t.position.rounded()), t.slots.indices.contains(index) else { return (nil, .none) }
        let accepts = layout.compactStyle != nil ? reaches(p) : layout.overlapping || t.moved || layout.bounds.contains(p)
        guard accepts else { return (nil, restore()) }
        let changed = index != selectedIndex
        if !layout.overlapping { selectedIndex = index }
        if layout.labelSizes.indices.contains(index) { reveal(at: CGFloat(index)) }
        let pick = layout.overlapping && t.moved && !changed ? nil : Pick(index: index, changed: changed)
        return (pick, .selection(CGFloat(index), animated: true))
    }

    public mutating func cancel() -> Change {
        guard tracking != nil else { return .none }
        tracking = nil
        lifted = false
        return restore()
    }

    private mutating func restore() -> Change {
        if let selectedIndex { return .selection(CGFloat(selectedIndex), animated: true) }
        position = nil
        return .layout(.immediate)
    }

    private func reaches(_ p: CGPoint) -> Bool {
        layout.bounds.insetBy(dx: -Self.compactReach, dy: -Self.compactReach).contains(p)
    }
}
