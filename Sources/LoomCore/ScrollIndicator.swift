import CLoomBridge
import Foundation

public enum LoomScrollIndicator {
    public struct Style: Equatable {
        public var width: CGFloat, radius: CGFloat, inset: CGFloat, day: LoomColor?, night: LoomColor?
        public var top: CGFloat?, bottom: CGFloat?, hoverWidth: CGFloat?, hold: TimeInterval?, fade: TimeInterval?

        public init(width: CGFloat, radius: CGFloat, inset: CGFloat, day: LoomColor?, night: LoomColor?,
                    top: CGFloat? = nil, bottom: CGFloat? = nil, hoverWidth: CGFloat? = nil, hold: TimeInterval? = nil, fade: TimeInterval? = nil) {
            (self.width, self.radius, self.inset, self.day, self.night) = (width, radius, inset, day, night)
            (self.top, self.bottom, self.hoverWidth, self.hold, self.fade) = (top, bottom, hoverWidth, hold, fade)
        }
    }

    static func indicator(_ style: Style?) -> LoomIndicatorStyle {
        .init(width: Double(style?.width ?? .nan), expanded: Double(style?.hoverWidth ?? .nan), inset: Double(style?.inset ?? .nan),
              radius: Double(style?.radius ?? .nan), top: Double(style?.top ?? .nan), bottom: Double(style?.bottom ?? .nan), styled: style != nil)
    }

    public static var style: Style?

    public static func trackInsets(scroller: (top: CGFloat, bottom: CGFloat), chrome: (top: CGFloat, bottom: CGFloat), style: Style?) -> (top: CGFloat, bottom: CGFloat) {
        if loomRustControls {
            let result = loom_indicator_insets(indicator(style), scroller.top, scroller.bottom, chrome.top, chrome.bottom)
            return (CGFloat(result.x), CGFloat(result.y))
        }
        return (style?.top.map { max(scroller.top, chrome.top) + $0 } ?? scroller.top,
         style?.bottom.map { max(scroller.bottom, chrome.bottom) + $0 } ?? scroller.bottom)
    }

    public static func width(expanded: Bool, style: Style?) -> CGFloat {
        loomRustControls ? loom_indicator_width(indicator(style), expanded) : expanded ? style?.hoverWidth ?? max(LoomScroller.hoverWidth, style?.width ?? 0) : style?.width ?? LoomScroller.width
    }

    public static func inset(style: Style?) -> CGFloat { loomRustControls ? loom_indicator_inset(indicator(style)) : style?.inset ?? LoomScroller.inset }

    public static func radius(width: CGFloat, expanded: Bool, style: Style?) -> CGFloat {
        loomRustControls ? loom_indicator_radius(indicator(style), width, expanded) : expanded ? width / 2 : min(style?.radius ?? width / 2, width / 2)
    }

    public static func color(dark: Bool, style: Style?) -> LoomColor? { dark ? style?.night : style?.day }
    public static func holdTime(style: Style?) -> TimeInterval { style?.hold ?? LoomScroller.hold }
    public static func fadeTime(style: Style?) -> TimeInterval { style?.fade ?? LoomScroller.fade }

    public static func strength(age: TimeInterval, style: Style?) -> Double {
        LoomScroller.strength(after: age, hold: holdTime(style: style), fade: fadeTime(style: style))
    }
}
