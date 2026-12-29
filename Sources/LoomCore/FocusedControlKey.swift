import Foundation

public enum LoomFocusedControlKey: Equatable {
    case activate
    case clear
    case adjust(Int)

    public static func canActivate(_ element: Element) -> Bool {
        ![.segments, .chart, .chartPreview, .chartLegend, .pieChart].contains(element.kind) && !(element.kind == .button && element.style.disabled)
    }

    public static func consumesWhenBusy(_ name: String) -> Bool { name == "left" || name == "right" }

    public static func action(for name: String, on element: Element) -> Self? {
        switch name {
        case "space", "return", "enter": return .activate
        case "escape": return .clear
        case "left", "right":
            guard element.kind == .slider || element.kind == .stepSlider else { return nil }
            return .adjust((name == "right") != element.style.flipsForRightToLeft ? 1 : -1)
        case "up", "down": return element.kind == .slider && element.style.vertical ? .adjust(name == "up" ? 1 : -1) : nil
        default: return nil
        }
    }

    public static func handle(_ name: String, on element: Element, isBusy: Bool,
                              clear: () -> Void, activate: () -> Void, adjust: (Int) -> Void) -> Bool {
        guard let action = action(for: name, on: element) else { return isBusy && consumesWhenBusy(name) }
        switch action {
        case .clear: clear()
        case _ where isBusy: break
        case .activate: if canActivate(element) { activate() }
        case let .adjust(direction): if !element.style.disabled { adjust(direction) }
        }
        return true
    }

    public static func scrollStep(for name: String, back: Bool, page: CGFloat, includesArrows: Bool = false) -> CGFloat? {
        switch name.lowercased() {
        case "pageup": return -page
        case "pagedown": return page
        case "space": return back ? -page : page
        case "home": return -.greatestFiniteMagnitude
        case "end": return .greatestFiniteMagnitude
        case "up" where includesArrows: return -40
        case "down" where includesArrows: return 40
        default: return nil
        }
    }
}
