import CLoomBridge
import LoomBridge
import Foundation

public typealias LoomAccessibilityText = (string: NSString, links: [(range: NSRange, target: String)])

public enum LoomAccessibilityRole: UInt8 {
    case button, checkBox, radioButton, toggle, staticText, link, image, slider, levelIndicator, progressIndicator, group, row, menuItem, tabGroup, textField, radioGroup

    static func decoded(_ code: UInt8) -> Self? { Self(rawValue: code) }
    public init?(named name: String) {
        guard !name.isEmpty else { return nil }
        if loomRustControls {
            guard name.utf8.count <= 32, let role = Self.decoded(loom_access_named(Array(name.utf8), name.utf8.count)) else { return nil }
            self = role
            return
        }
        switch name {
        case "button", "buttonWithChildren": self = .button
        case "checkBox", "checkbox": self = .checkBox
        case "radioButton", "radio": self = .radioButton
        case "switch": self = .toggle
        case "staticText", "staticTextValue", "text", "sensitive": self = .staticText
        case "link": self = .link
        case "image": self = .image
        case "slider": self = .slider
        case "levelIndicator": self = .levelIndicator
        case "progressIndicator": self = .progressIndicator
        case "group", "groupWithChildren": self = .group
        case "row": self = .row
        case "menuItem": self = .menuItem
        case "tabGroup": self = .tabGroup
        default: return nil
        }
    }

    private static func flags(_ name: String) -> UInt8 { name.isEmpty ? 0 : loom_access_flags(Array(name.utf8.prefix(33)), name.utf8.prefix(33).count) }
    public static func exposesChildren(named name: String) -> Bool { loomRustControls ? flags(name) & 8 != 0 : name == "groupWithChildren" || name == "buttonWithChildren" }
    public static func exposesNestedChildren(named name: String) -> Bool { loomRustControls ? flags(name) & 4 != 0 : exposesChildren(named: name) || Self(named: name) == .tabGroup }
    public static func isWithheld(_ role: String?, readsSensitive: @autoclosure () -> Bool) -> Bool {
        if loomRustControls { let bits = flags(role ?? ""); return bits == 1 || bits == 2 && !readsSensitive() }
        return role == "none" || role == "sensitive" && !readsSensitive()
    }
    static func trimmed(_ text: String, chevrons: Bool) -> String {
        let answer = loom_access_trim(Array(text.utf8), text.utf8.count, chevrons)
        return (try? answer.bytes()).map { String(decoding: $0, as: UTF8.self) } ?? text
    }

    public static func clippedFrame(_ frame: CGRect, visible: CGRect, clipped: Bool, includesOffscreen: Bool, trusted: Bool) -> CGRect {
        if loomRustControls {
            let choice = loom_access_shown_frame(clipped, includesOffscreen, trusted, !visible.isNull && !visible.isEmpty)
            return choice == 1 ? frame : choice == 2 ? visible : .zero
        }
        if includesOffscreen && !clipped && trusted { return frame }
        guard !visible.isNull && !visible.isEmpty else { return .zero }
        return !clipped && trusted ? frame : visible
    }

    public var holdsState: Bool { self == .checkBox || self == .radioButton || self == .toggle }
}

public protocol LoomAccessibilityReader {
    var hasAdjustables: Bool { get }
    var readsSensitive: Bool { get }
    var hidesText: Bool { get }
    func pressAction(for e: Element) -> Int32?
    func isReadable(_ e: Element) -> Bool
    func offersTextActions(_ e: Element) -> Bool
    func styledText(_ e: Element) -> LoomAccessibilityText?
    func secretText(_ e: Element) -> String?
    func readsParts(of e: Element) -> Bool
    func shownChoice(_ e: Element) -> Bool
    func shownStep(_ e: Element, count: Int) -> Int
    func shownChart(_ e: Element) -> ChartAccessibility
    func fieldValue(_ e: Element) -> String?
}

public extension LoomAccessibilityReader {
    var hidesText: Bool { false }

    func role(of e: Element) -> LoomAccessibilityRole? {
        var parsedText: NSString?
        return role(of: e, parsedText: &parsedText)
    }

    func role(of e: Element, parsedText: inout NSString?) -> LoomAccessibilityRole? {
        let explicit = e.style.accessibilityRole
        if explicit == "none" { return nil }
        if let role = LoomAccessibilityRole(named: explicit) { return role }
        if loomRustControls {
            let press = pressAction(for: e) != nil
            let role = loom_access_role(e.kind.rawValue, .init(adjust: hasAdjustables && e.style.onAccessibilityAdjust != nil, tap: e.style.onTap != nil,
                press: press, labelled: !e.style.accessibilityLabel.isEmpty, checkmark: !e.style.checkmark.isEmpty))
            if role == 254 { return holdsReadableViews(e) ? nil : .group }
            guard role == 253 else { return LoomAccessibilityRole.decoded(role) }
            let text = styledText(e)
            parsedText = text?.string
            return LoomAccessibilityRole.decoded(loom_access_text(offersTextActions(e), e.layoutParent?.kind == .button || e.layoutParent?.style.onTap != nil,
                press, text?.links.isEmpty == false, e.singleLink(in: text) != nil))
        }
        if hasAdjustables, e.style.onAccessibilityAdjust != nil, e.style.onTap == nil, pressAction(for: e) == nil { return .slider }
        switch e.kind {
        case .text:
            if offersTextActions(e) { return .group }
            if e.layoutParent?.kind == .button || e.layoutParent?.style.onTap != nil { return nil }
            if pressAction(for: e) != nil { return .button }
            guard let text = styledText(e) else { return .staticText }
            parsedText = text.string
            if text.links.isEmpty { return .staticText }
            return e.singleLink(in: text) == nil ? .group : .link
        case .button: return .button
        case .toggle: return .checkBox
        case .slider, .stepSlider: return .slider
        case .progress: return .progressIndicator
        case .image: return !e.style.checkmark.isEmpty ? .checkBox : (e.style.accessibilityLabel.isEmpty ? nil : .image)
        case .textField, .searchField, .tokenField: return .textField
        case .segments: return .radioGroup
        case .chart: return .image
        case .chartPreview: return .slider
        case .chartLegend: return .group
        default:
            if e.style.onTap != nil || pressAction(for: e) != nil { return .button }
            return e.style.accessibilityLabel.isEmpty || holdsReadableViews(e) ? nil : .group
        }
    }

    private func holdsReadableViews(_ e: Element) -> Bool {
        e.children.contains { child in
            guard !child.style.hidden, child.style.accessibilityRole != "none", LoomFocusTraversal.speaksChild(child, in: e) else { return false }
            return child.kind.isScroll || child.kind.isFieldInput || !child.style.accessibilityLabel.isEmpty
                || isReadable(child) || role(of: child) != nil || holdsReadableViews(child)
        }
    }

    func text(of e: Element, parsed: NSString? = nil) -> String {
        if hidesText { return "" }
        let raw: String
        if !e.style.secretText.isEmpty {
            raw = readsSensitive ? secretText(e) ?? "" : ""
        } else if let styled = parsed ?? styledText(e)?.string {
            raw = styled as String
        } else {
            raw = e.style.text
        }
        if loomRustControls { return LoomAccessibilityRole.trimmed(raw, chevrons: false) }
        let solid = { (c: Unicode.Scalar) in (33...126).contains(c.value) || c.properties.isAlphabetic }
        guard let first = raw.unicodeScalars.first, let last = raw.unicodeScalars.last, !solid(first) || !solid(last) else { return raw }
        return raw.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

public extension Element {
    func singleLink(in content: @autoclosure () -> LoomAccessibilityText?) -> String? {
        guard style.onTap == nil, let text = content(), text.links.count == 1, let link = text.links.first,
              link.range.location >= 0, NSMaxRange(link.range) <= text.string.length else { return nil }
        if loomRustControls {
            let s = text.string as String
            return loom_access_single_link(Array(s.utf8), s.utf8.count, link.range.location, link.range.length) ? link.target : nil
        }
        let whole = text.string.trimmingCharacters(in: .whitespacesAndNewlines)
        let part = text.string.substring(with: link.range).trimmingCharacters(in: .whitespacesAndNewlines)
        return !whole.isEmpty && part == whole ? link.target : nil
    }
}
