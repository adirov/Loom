import Foundation

public struct LoomHoverTargets {
    public typealias Target = (element: Element, local: CGPoint)

    public struct Questions: OptionSet, Sendable {
        public let rawValue: UInt8
        public init(rawValue: UInt8) { self.rawValue = rawValue }
        public static let action = Questions(rawValue: 1)
        public static let color = Questions(rawValue: 2)
        public static let content = Questions(rawValue: 4)
        public static let scrub = Questions(rawValue: 8)
        public static let segments = Questions(rawValue: 16)
        public static let chart = Questions(rawValue: 32)

        public init(in runtime: LoomRustSession, color: Bool, content: Bool, segments: Bool, chart: Bool = false) {
            self = []
            if runtime.hoverHandlers { insert(.action) }
            if runtime.scrubHandlers { insert(.scrub) }
            if color { insert(.color) }
            if content { insert(.content) }
            if segments { insert(.segments) }
            if chart { insert(.chart) }
        }
    }

    public private(set) var action: Target?
    public private(set) var color: Target?
    public private(set) var content: Target?
    public private(set) var scrub: Target?
    public private(set) var segments: Target?
    public private(set) var chart: Target?
    private var open: Questions

    public init(_ questions: Questions = []) { open = questions }

    public var isComplete: Bool { open.isEmpty }

    public mutating func take(_ e: Element, at local: CGPoint, hasFeedback: (Element) -> Bool = { _ in false },
                              changesContent: (Element) -> Bool, hasGlass: (Element) -> Bool) {
        let style = e.style
        if open.contains(.chart), e.kind == .chart || e.kind == .pieChart {
            chart = (e, local)
            open.remove(.chart)
        }
        guard !open.isEmpty, !style.disabled else { return }
        if open.contains(.action), style.onHover != nil {
            action = (e, local)
            open.remove(.action)
        }
        if open.contains(.color), style.hoverColor != nil || hasFeedback(e) {
            color = (e, local)
            open.remove(.color)
        }
        if open.contains(.content), changesContent(e) {
            content = (e, local)
            open.remove(.content)
        }
        if open.contains(.scrub), e.kind == .slider, style.onScrub != nil {
            scrub = (e, local)
            open.remove(.scrub)
        }
        if open.contains(.segments), e.kind == .segments, hasGlass(e) {
            segments = (e, local)
            open.remove(.segments)
        }
    }

    public mutating func drop(where isBusy: (Element) -> Bool) {
        if let action, isBusy(action.element) { self.action = nil }
        if let color, isBusy(color.element) { self.color = nil }
        if let content, isBusy(content.element) { self.content = nil }
        if let scrub, isBusy(scrub.element) { self.scrub = nil }
        if let segments, isBusy(segments.element) { self.segments = nil }
        if let chart, isBusy(chart.element) { self.chart = nil }
    }
}

struct HoveredElement {
    private weak var current: Element?
    private var kept: Element?
    private let isKept: Bool

    init(isKept: Bool) { self.isKept = isKept }

    var element: Element? {
        get { current }
        set {
            current = newValue
            if isKept { kept = newValue }
        }
    }
}

public enum LoomPointerShape {
    public static let hand = "pointingHand"
    public static let beam = "iBeam"

    public static func textAction(_ name: String?) -> String? {
        name.map { LoomCursorName(named: $0) == nil ? hand : $0 }
    }

    public static func overText(isConcealed: Bool, action: @autoclosure () -> String?, isLink: @autoclosure () -> Bool,
                                isField: @autoclosure () -> Bool = false, isSelectable: @autoclosure () -> Bool) -> String? {
        if isConcealed { return hand }
        if let action = textAction(action()) { return action }
        if isLink() { return hand }
        return isField() || isSelectable() ? beam : nil
    }

    public static func belongs(to e: Element, pointsAtButtons: Bool = false, isInteractive: (Element) -> Bool) -> Bool {
        let style = e.style
        if !style.cursor.isEmpty || e.kind == .stepSlider && isInteractive(e) { return true }
        return pointsAtButtons && !style.disabled && (e.kind == .button || style.onTap != nil) && style.accessibilityRole != "none"
    }

    public static func name(of e: Element, isOverStep: @autoclosure () -> Bool) -> String? {
        if !e.style.cursor.isEmpty { return e.style.cursor }
        return e.kind != .stepSlider || isOverStep() ? hand : nil
    }
}
