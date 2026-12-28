import CLoomBridge
import Foundation
import LoomGeometry

public struct LoomScroller {
    public static let reach: CGFloat = 12, shortest: CGFloat = 24, squeezed: CGFloat = 8
    public static let width: CGFloat = 3, hoverWidth: CGFloat = 7, inset: CGFloat = 2, hold = 1.0, fade = 0.3
    private let start: CGFloat, track: CGFloat, visible: CGFloat, content: CGFloat
    fileprivate var bar: LoomScrollBar { .init(start: start, track: track, visible: visible, content: content) }
    public init(start: CGFloat, track: CGFloat, visible: CGFloat, content: CGFloat) { (self.start, self.track, self.visible, self.content) = (start, track, visible, content) }
    public var isNeeded: Bool { loom_bar_needed(bar) }
    public static func strength(after age: Double) -> Double { strength(after: age, hold: hold, fade: fade) }
    public static func strength(after age: Double, hold: Double, fade: Double) -> Double {
        loom_bar_strength(age, hold, fade)
    }
    public func length(at offset: CGFloat) -> CGFloat {
        loom_bar_length(bar, offset)
    }
    public func position(at offset: CGFloat, length: CGFloat) -> CGFloat {
        loom_bar_position(bar, offset, length)
    }
    public func offset(dragging point: CGFloat, grab: CGFloat, length: CGFloat) -> CGFloat {
        loom_bar_offset(bar, point, grab, length)
    }
}
public enum LoomScrollerPress: Equatable {
    case holds(grab: CGFloat, moves: Bool), pages(CGFloat)
    public init(at point: CGFloat, knob: CGFloat, length: CGFloat, jumps: Bool, page: CGFloat) {
        let r = loom_bar_press(point, knob, length, jumps, page)
        self = r.holds ? .holds(grab: r.amount, moves: r.moves) : .pages(r.amount)
    }
}

public struct LoomScrollTrack {
    public let width: CGFloat, top: CGFloat, length: CGFloat
    public let style: LoomScrollIndicator.Style?
    private let offset: CGFloat, scroller: LoomScroller, fixedWidths: (resting: CGFloat, expanded: CGFloat)?

    public init?(width: CGFloat, height: CGFloat, contentHeight: CGFloat, scrollerInsets: (top: CGFloat, bottom: CGFloat),
                 chromeInsets: (top: CGFloat, bottom: CGFloat), style: LoomScrollIndicator.Style?, margin: CGFloat = 0,
                 fixedWidths: (resting: CGFloat, expanded: CGFloat)? = nil, minimumTrack: CGFloat = 0, offset: CGFloat = 0) {
        (self.width, self.style, self.fixedWidths, self.offset) = (width, style, fixedWidths, offset)
        let result = loom_indicator_track(LoomScrollIndicator.indicator(style), height, contentHeight, scrollerInsets.top, scrollerInsets.bottom, chromeInsets.top, chromeInsets.bottom, margin, minimumTrack)
        guard result.needed else { return nil }
        (top, length) = (CGFloat(result.top), CGFloat(result.length))
        scroller = LoomScroller(start: result.start, track: result.track, visible: height, content: contentHeight)
    }
    public init?(_ element: Element, style: LoomScrollIndicator.Style?, margin: CGFloat = 0, fixedWidths: (CGFloat, CGFloat)? = nil) {
        self.init(width: element.frame.width, height: element.frame.height, contentHeight: element.contentSize.height,
                  scrollerInsets: element.shownScrollerInsets, chromeInsets: (element.contentInsetTop, element.contentInsetBottom),
                  style: style, margin: margin, fixedWidths: fixedWidths, offset: element.scrollPosition)
    }
    package func indicator(_ value: CGFloat?) -> LoomIndicatorKnob {
        .init(bar: scroller.bar, style: LoomScrollIndicator.indicator(style), width: width,
              normal: Double(fixedWidths?.resting ?? .nan), hover: Double(fixedWidths?.expanded ?? .nan), offset: Double(value ?? offset))
    }
    public var knob: CGRect { rect(expanded: false) }
    public func rect(at offset: CGFloat? = nil, expanded: Bool, scale: CGFloat? = nil) -> CGRect {
        let rect = loom_indicator_frame(indicator(offset), expanded, Double(scale ?? .nan))
        return CGRect(x: rect.x, y: rect.y, width: rect.width, height: rect.height)
    }
    public func contains(_ point: CGPoint, at offset: CGFloat? = nil) -> Bool {
        loom_indicator_contains(indicator(offset), point.x, point.y, top, length)
    }
    public func offset(at y: CGFloat, grab: CGFloat, from offset: CGFloat? = nil, scale: CGFloat? = nil) -> CGFloat {
        loom_indicator_drag(indicator(offset), y, grab, Double(scale ?? .nan))
    }
}
