import CLoomBridge
import Foundation
import LoomCore

enum LoomAccessibilityPart: Equatable {
    case nothing, ownParts, native, scrollArea, item(LoomAccessibilityRole, holdsChildren: Bool), pages, children
}

extension LoomAccessibilityHost {
    func accessibilityPart(of e: Element, isOffered: () -> Bool = { true }) -> LoomAccessibilityPart {
        let role = e.style.accessibilityRole
        if loomRustControls {
            let kind = e.kind.rawValue, hidden = e.style.hidden || role == "none"
            let first = loom_access_part(kind, hidden, role == "sensitive", readsSensitive, !hidden && hasOwnParts(e),
                                         !hidden && hasNativeView(e), e.isScrollArea && role.isEmpty, runtime.hasPagers && e.isPager)
            if first == 0 { return .nothing }
            if first == 1, e.kind == .segments { return .ownParts }
            guard isOffered() else { return .nothing }
            switch first {
            case 1: return .ownParts
            case 2: return .native
            case 3: return .scrollArea
            case let code:
                if let spoken = accessibilityRole(for: e) { return .item(spoken, holdsChildren: LoomAccessibilityRole.exposesChildren(named: role)) }
                return code == 5 ? .pages : .children
            }
        }
        if e.style.hidden || role == "none" { return .nothing }
        if e.kind == .segments, hasOwnParts(e) { return .ownParts }
        guard isOffered(), role != "sensitive" || readsSensitive else { return .nothing }
        if hasOwnParts(e) { return .ownParts }
        if hasNativeView(e) { return .native }
        if e.isScrollArea, role.isEmpty { return .scrollArea }
        if let spoken = accessibilityRole(for: e) { return .item(spoken, holdsChildren: LoomAccessibilityRole.exposesChildren(named: role)) }
        return runtime.hasPagers && e.isPager ? .pages : .children
    }
}

enum LoomAccessibilityReveal {
    static func scroll(to e: Element, everywhere: Bool, isAttached: () -> Bool, _ move: (Element, CGFloat) -> Void) {
        var parent = e.layoutParent
        while let ancestor = parent {
            if everywhere, !isAttached() { return }
            if ancestor.kind.isScroll {
                let frame = LoomFocusTraversal.absoluteFrame(e), viewport = LoomFocusTraversal.absoluteFrame(ancestor)
                let isStrip = ancestor.kind == .hscroll
                let distance = isStrip
                    ? distance(from: frame.minX, to: frame.maxX, into: viewport.minX, viewport.maxX)
                    : distance(from: frame.minY, to: frame.maxY, into: viewport.minY + ancestor.contentInsetTop, viewport.maxY - ancestor.contentInsetBottom)
                if let distance { move(ancestor, distance) }
                if !isStrip, !everywhere { return }
            }
            parent = ancestor.layoutParent
        }
    }

    private static func distance(from start: CGFloat, to end: CGFloat, into low: CGFloat, _ high: CGFloat) -> CGFloat? {
        if loomRustControls { let d = loom_access_distance(start, end, low, high); return d.isNaN ? nil : d }
        if start < low { return start - low }
        return end > high ? min(end - high, start - low) : nil
    }
}
