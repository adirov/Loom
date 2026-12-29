import CLoomBridge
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

    private var look: LoomSegmentsLook {
        LoomSegmentsLook(width: bounds.width, height: bounds.height, customHeight: Double(compactStyle?.height ?? 0),
                         minimum: Double(compactStyle?.minimumSlotWidth ?? 0), inset: Double(compactStyle?.titleInset ?? 0),
                         selection: Double(compactStyle?.selectionInset ?? 0), compact: compact, custom: compactStyle != nil,
                         overlapping: overlapping, rightToLeft: rightToLeft, fillsHeight: fillsHeight)
    }

    private var labelWidths: [Double] { labelSizes.map { Double($0.width) } }

    public var controlHeight: CGFloat { loom_segments_height(look) }

    public var selectionInset: CGFloat { compactStyle?.selectionInset ?? LoomSegmentsGeometry.lensInset }
    public var slotInset: CGFloat { compactStyle == nil ? LoomSegmentsGeometry.lensInset : 0 }
    public var availableWidth: CGFloat { max(0, bounds.width - slotInset * 2) }
    public var springDuration: TimeInterval { compactStyle?.springDuration ?? 0.4 }
    public var rightToLeft: Bool { elementRightToLeft || compactStyle?.rightToLeft == true }

    public var slotWidths: [CGFloat] {
        var widths = labelWidths
        loom_segments_widths(look, &widths, widths.count)
        return widths.map { CGFloat($0) }
    }

    public var maximumScrollOffset: CGFloat { loom_segments_maximum(look, labelWidths, labelSizes.count) }

    public func slots(scrollOffset: CGFloat) -> [CGRect] {
        var slots = [LoomControlRect](repeating: LoomControlRect(), count: labelSizes.count)
        loom_segments_slots(look, labelWidths, slots.count, scrollOffset, &slots, slots.count)
        return slots.map(LoomStepSliderGeometry.rect)
    }

    public func pillFrame(at position: CGFloat, slots: [CGRect]) -> CGRect {
        let frame = LoomSegmentsGeometry.selectionFrame(at: position, slots: slots)
        return overlapping || compactStyle != nil ? frame.insetBy(dx: selectionInset, dy: selectionInset) : frame
    }

    public func labelFrame(size: CGSize, slot: CGRect, scale: CGFloat) -> CGRect {
        LoomStepSliderGeometry.rect(loom_segments_label(look, LoomVectorPoint(x: size.width, y: size.height), LoomControlRect(slot), scale))
    }

    public func textFrame(size: CGSize, label: CGSize, scale: CGFloat) -> CGRect {
        let label = LoomVectorPoint(x: label.width, y: label.height)
        return LoomStepSliderGeometry.rect(loom_segments_text(look, LoomVectorPoint(x: size.width, y: size.height), label, scale))
    }

    public func iconFrame(at index: Int, textWidth: CGFloat, label: CGSize, scale: CGFloat) -> CGRect {
        LoomStepSliderGeometry.rect(loom_segments_icon(look, index, textWidth, LoomVectorPoint(x: label.width, y: label.height), scale))
    }

    public func pressedSlot(at p: CGPoint, slots: [CGRect]) -> Int? {
        let hit = loom_segments_hit(look, p.x, slots.map { LoomControlRect($0) }, slots.count)
        return hit < 0 ? nil : hit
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
    private var settlesAt: TimeInterval = 0
    private var viewportWidth: CGFloat = -1
    private var tracking: Tracking?

    public var selectedIndex: Int? {
        get { choice.index }
        set { choice.index = newValue }
    }
    public var isTracking: Bool { tracking != nil }
    public var slots: [CGRect] { layout.slots(scrollOffset: scrollOffset) }

    public init() {}

    public mutating func follow(_ steps: Value, overlapping: Bool, index: Int?, count: Int) -> (restarts: Bool, change: Change) {
        let next = overlapping ? steps : .null
        defer { options = next }
        if options != next || overlapping && isTracking && selectedIndex != index {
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
