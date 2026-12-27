import CLoomBridge
import Foundation

public extension Element {
    func inHitShape(_ point: CGPoint, hosted: Bool? = nil) -> Bool {
        hosted ?? (!style.roundHit || Self.inHitCircle(frame.size, point))
    }
    package static func inHitCircle(_ size: CGSize, _ point: CGPoint) -> Bool {
        let radius = min(size.width, size.height) / 2, x = point.x - size.width / 2, y = point.y - size.height / 2
        return x * x + y * y <= radius * radius
    }
    var opensMenu: Bool { loomRustControls ? loom_menu_element_opens(style.onMenu != nil, style.disabled) : style.onMenu != nil && !style.disabled }
    var menuOwner: Element? { sequence(first: self, next: \.parent).first(where: \.opensMenu) }

    var isInteractive: Bool {
        if style.disabled && style.onTap == nil { return false }
        switch kind {
        case .toggle: return style.binding != nil || style.onTap != nil || style.onChange != nil
        case .slider: return style.binding != nil || style.onChange != nil
        case .stepSlider: return !style.disabled && (style.binding != nil || style.onChange != nil)
        case .pieChart: return true
        case .segments, .chart, .chartPreview, .chartLegend, .button: return !style.disabled
        default: return style.onTap != nil || style.onLongPress != nil
        }
    }
}
