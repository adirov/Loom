import CLoomBridge
import Foundation
import LoomGeometry

public struct LoomScroller {
    public static let reach: CGFloat = 12, shortest: CGFloat = 24, squeezed: CGFloat = 8
    public static let width: CGFloat = 3, hoverWidth: CGFloat = 7, inset: CGFloat = 2
    public static let hold = 1.0, fade = 0.3

    private let start: CGFloat, track: CGFloat, visible: CGFloat, content: CGFloat
    fileprivate var bar: LoomScrollBar { .init(start: start, track: track, visible: visible, content: content) }
    public init(start: CGFloat, track: CGFloat, visible: CGFloat, content: CGFloat) {
        (self.start, self.track, self.visible, self.content) = (start, track, visible, content)
    }
    public var isNeeded: Bool { loomRustControls ? loom_bar_needed(bar) : content > visible + 1 }
    private var end: CGFloat { content - visible }

    public static func strength(after age: Double) -> Double { strength(after: age, hold: hold, fade: fade) }

    public static func strength(after age: Double, hold: Double, fade: Double) -> Double {
        if loomRustControls { return loom_bar_strength(age, hold, fade) }
        guard fade > 0 else { return age < hold ? 1 : 0 }
        return max(0, min(1, (hold + fade - age) / fade))
    }

    public func length(at offset: CGFloat) -> CGFloat {
        if loomRustControls { return loom_bar_length(bar, offset) }
        let full = min(track, max(Self.shortest, track * visible / content))
        let past = max(0, -offset, offset - end)
        return max(min(full, Self.squeezed), full - past)
    }

    public func position(at offset: CGFloat, length: CGFloat) -> CGFloat {
        if loomRustControls { return loom_bar_position(bar, offset, length) }
        return start + (track - length) * min(1, max(0, offset / end))
    }

    public func offset(dragging point: CGFloat, grab: CGFloat, length: CGFloat) -> CGFloat {
        if loomRustControls { return loom_bar_offset(bar, point, grab, length) }
        return min(1, max(0, (point - start - length * grab) / max(1, track - length))) * end
    }
}

public enum LoomScrollerPress: Equatable {
    case holds(grab: CGFloat, moves: Bool)
    case pages(CGFloat)

    public init(at point: CGFloat, knob: CGFloat, length: CGFloat, jumps: Bool, page: CGFloat) {
        if loomRustControls {
            let result = loom_bar_press(point, knob, length, jumps, page)
            self = result.holds ? .holds(grab: result.amount, moves: result.moves) : .pages(result.amount)
        } else if point >= knob, point <= knob + length {
            self = .holds(grab: (point - knob) / length, moves: false)
        } else if jumps {
            self = .holds(grab: 0.5, moves: true)
        } else {
            self = .pages(point < knob ? -page : page)
        }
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
        if loomRustControls {
            let result = loom_indicator_track(LoomScrollIndicator.indicator(style), height, contentHeight, scrollerInsets.top, scrollerInsets.bottom, chromeInsets.top, chromeInsets.bottom, margin, minimumTrack)
            guard result.needed else { return nil }
            (top, length) = (CGFloat(result.top), CGFloat(result.length))
            scroller = LoomScroller(start: result.start, track: result.track, visible: height, content: contentHeight)
            return
        }
        let insets: (top: CGFloat, bottom: CGFloat) = style != nil ? LoomScrollIndicator.trackInsets(scroller: scrollerInsets, chrome: chromeInsets, style: style) : (max(0, scrollerInsets.top), max(0, scrollerInsets.bottom))
        (top, length) = (insets.top, height - insets.top - insets.bottom)
        scroller = LoomScroller(start: top + margin, track: minimumTrack > 0 ? max(minimumTrack, length - margin * 2) : length - margin * 2, visible: height, content: contentHeight)
        guard (minimumTrack > 0 || length > margin * 2), scroller.isNeeded else { return nil }
    }
    public init?(_ element: Element, style: LoomScrollIndicator.Style?, margin: CGFloat = 0, fixedWidths: (CGFloat, CGFloat)? = nil) {
        self.init(width: element.frame.width, height: element.frame.height, contentHeight: element.contentSize.height,
                  scrollerInsets: element.shownScrollerInsets, chromeInsets: (element.contentInsetTop, element.contentInsetBottom),
                  style: style, margin: margin, fixedWidths: fixedWidths, offset: element.scrollOffset.y)
    }
    private func indicator(_ value: CGFloat?) -> LoomIndicatorKnob {
        .init(bar: scroller.bar, style: LoomScrollIndicator.indicator(style), width: width,
              normal: Double(fixedWidths?.resting ?? .nan), hover: Double(fixedWidths?.expanded ?? .nan), offset: Double(value ?? offset))
    }
    public var knob: CGRect { rect(expanded: false) }
    public func rect(at offset: CGFloat? = nil, expanded: Bool, scale: CGFloat? = nil) -> CGRect {
        if loomRustControls {
            let rect = loom_indicator_frame(indicator(offset), expanded, Double(scale ?? .nan))
            return CGRect(x: rect.x, y: rect.y, width: rect.width, height: rect.height)
        }
        let at = offset ?? self.offset, rawLength = scroller.length(at: at), height = scale.map { (rawLength * $0).rounded() / $0 } ?? rawLength
        let rawY = scroller.position(at: at, length: height), y = scale.map { (rawY * $0).rounded() / $0 } ?? rawY
        let w = fixedWidths.map { expanded ? $0.expanded : $0.resting } ?? LoomScrollIndicator.width(expanded: expanded, style: style)
        return CGRect(x: width - LoomScrollIndicator.inset(style: style) - w, y: y, width: w, height: height)
    }
    public func contains(_ point: CGPoint, at offset: CGFloat? = nil) -> Bool {
        if loomRustControls { return loom_indicator_contains(indicator(offset), point.x, point.y, top, length) }
        let edge = width - LoomScroller.reach, left = style == nil ? edge : min(edge, rect(at: offset, expanded: false).minX, rect(at: offset, expanded: true).minX)
        return point.x >= left && point.x <= width && point.y >= top && point.y < top + length
    }
    public func offset(at y: CGFloat, grab: CGFloat, from offset: CGFloat? = nil, scale: CGFloat? = nil) -> CGFloat {
        if loomRustControls { return loom_indicator_drag(indicator(offset), y, grab, Double(scale ?? .nan)) }
        return scroller.offset(dragging: y, grab: grab, length: rect(at: offset, expanded: false, scale: scale).height)
    }
}
