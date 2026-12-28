import CLoomBridge
import LoomBridge
import Foundation

public typealias LoomAccessibilityText = (string: NSString, links: [(range: NSRange, target: String)])

public enum LoomAccessibilityRole: UInt8 {
    case button, checkBox, radioButton, toggle, staticText, link, image, slider, levelIndicator, progressIndicator, group, row, menuItem, tabGroup, textField, radioGroup, scrollBar, codeField, timePicker, tokens

    static func decoded(_ code: UInt8) -> Self? { Self(rawValue: code) }
    public init?(named name: String) {
        guard !name.isEmpty else { return nil }
        guard name.utf8.count <= 32, let role = Self.decoded(loom_access_named(Array(name.utf8), name.utf8.count)) else { return nil }
        self = role
    }

    private static func flags(_ name: String) -> UInt8 { name.isEmpty ? 0 : loom_access_flags(Array(name.utf8.prefix(33)), name.utf8.prefix(33).count) }
    public static func exposesChildren(named name: String) -> Bool { flags(name) & 8 != 0 }
    public static func exposesNestedChildren(named name: String) -> Bool { flags(name) & 4 != 0 }
    public static func isWithheld(_ role: String?, readsSensitive: @autoclosure () -> Bool) -> Bool {
        let bits = flags(role ?? "")
        return bits == 1 || bits == 2 && !readsSensitive()
    }
    static func trimmed(_ text: String, chevrons: Bool) -> String {
        let answer = loom_access_trim(Array(text.utf8), text.utf8.count, chevrons)
        return (try? answer.bytes()).map { String(decoding: $0, as: UTF8.self) } ?? text
    }

    public static func clippedFrame(_ frame: CGRect, visible: CGRect, clipped: Bool, includesOffscreen: Bool, trusted: Bool) -> CGRect {
        let choice = loom_access_shown_frame(clipped, includesOffscreen, trusted, !visible.isNull && !visible.isEmpty)
        return choice == 1 ? frame : choice == 2 ? visible : .zero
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
        return LoomAccessibilityRole.trimmed(raw, chevrons: false)
    }
}

public extension Element {
    func singleLink(in content: @autoclosure () -> LoomAccessibilityText?) -> String? {
        guard style.onTap == nil, let text = content(), text.links.count == 1, let link = text.links.first,
              link.range.location >= 0, NSMaxRange(link.range) <= text.string.length else { return nil }
        let s = text.string as String
        return loom_access_single_link(Array(s.utf8), s.utf8.count, link.range.location, link.range.length) ? link.target : nil
    }
}
