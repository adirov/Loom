import Foundation
import LoomGeometry

public enum LoomFocusTraversal {
    public static let revealMargin: CGFloat = 8

    public static func order(in runtime: LoomRustSession, keeping kept: Element?, isInteractive: (Element) -> Bool) -> [Element] {
        var out: [Element] = []
        func visit(_ e: Element, silent: Bool) {
            if e.style.hidden || e.style.skipsTab { return }
            let field = e.kind == .textField || e.kind.isFieldInput
            let silent = silent || e.style.accessibilityRole == "none"
            if e === kept || !e.style.disabled && (field || !silent && isInteractive(e)) {
                out.append(e)
                if !e.style.disabled, e.kind == .button { return }
            }
            if e.kind == .fits || e.isPager {
                if let chosen = selectedChild(of: e) { visit(chosen, silent: silent) }
                return
            }
            let children = e.lazyRows == nil ? e.children : e.children.sorted { rowIndex($0) < rowIndex($1) }
            for child in children { visit(child, silent: silent) }
        }
        visit(runtime.root, silent: false)
        return out
    }

    private static func rowIndex(_ row: Element) -> Int { row.locals.last?.asInt ?? 0 }

    private static func selectedChild(of element: Element) -> Element? {
        if element.kind == .fits { return element.chosenAlternative }
        let pages = element.layoutChildren
        return pages.isEmpty ? nil : pages[element.selectedPage]
    }

    private static func includes(_ child: Element, in parent: Element) -> Bool {
        !(parent.kind == .fits || parent.isPager) || selectedChild(of: parent) === child
    }

    package static func isSelected(_ element: Element) -> Bool {
        sequence(first: element, next: \.layoutParent).allSatisfy { child in
            child.layoutParent.map { includes(child, in: $0) } ?? true
        }
    }

    public static func isVisible(_ element: Element, in runtime: LoomRustSession, forTab: Bool) -> Bool {
        for child in sequence(first: element, next: \.parent) {
            if child.style.hidden || forTab && child.style.skipsTab { return false }
            if child === runtime.root { return true }
            if !child.kind.isTransparent, let container = child.layoutParent, !includes(child, in: container) { return false }
        }
        return false
    }

    static func speaksChild(_ child: Element, in parent: Element) -> Bool {
        let owner = parent.kind.isTransparent ? parent.layoutParent : parent
        guard let owner, owner.isPager else { return parent.hostsChosenAlternative(child) }
        guard let page = selectedChild(of: owner) else { return false }
        return child === page || child.kind.isTransparent && page.isDescendant(of: child)
    }

    public static func speaks(_ focused: Element?, inside row: Element, readsSensitive: @autoclosure () -> Bool) -> Bool {
        guard let focused, focused !== row else { return false }
        for e in sequence(first: focused, next: \.parent) {
            if e === row { return true }
            if e.style.hidden || LoomAccessibilityRole.isWithheld(e.style.accessibilityRole, readsSensitive: readsSensitive()) { return false }
        }
        return false
    }

    public static func isWithheld(_ e: Element, readsSensitive: Bool) -> Bool {
        sequence(first: e, next: \.parent).contains { $0.style.hidden || LoomAccessibilityRole.isWithheld($0.style.accessibilityRole, readsSensitive: readsSensitive) }
    }

    public static func fieldId(_ e: Element) -> String? {
        sequence(first: e, next: \.parent).first { !$0.style.id.isEmpty }?.style.id
    }

    public static func next(in items: [Element], after focused: Element?, forward: Bool) -> Element? {
        guard let index = items.firstIndex(where: { $0 === focused }) else { return forward ? items.first : items.last }
        return items[(index + (forward ? 1 : -1) + items.count) % items.count]
    }

    public static func firstScroll(in root: Element, isVisible: (Element) -> Bool = { !$0.style.hidden },
                                   matches: (Element) -> Bool = { $0.kind == .scroll && $0.maxScrollOffset > 0 }) -> Element? {
        guard isVisible(root) else { return nil }
        if matches(root) { return root }
        if root.kind == .fits || root.isPager { return selectedChild(of: root).flatMap { firstScroll(in: $0, isVisible: isVisible, matches: matches) } }
        for child in root.children {
            if let found = firstScroll(in: child, isVisible: isVisible, matches: matches) { return found }
        }
        return nil
    }

    public static func absoluteFrame(_ e: Element) -> CGRect { e.layoutFrameInRoot }

    private static func focusFrame(_ e: Element) -> CGRect { e.frameInRoot(from: e.frame) }

    package static func reveal(_ e: Element, scroll: (Element, CGFloat) -> Void) {
        for scrollView in sequence(first: e, next: \.layoutParent).dropFirst() where scrollView.kind.isScroll {
            let frame = focusFrame(e), viewport = focusFrame(scrollView), horizontal = scrollView.kind == .hscroll
            let start = horizontal ? frame.minX - viewport.minX : frame.minY - (viewport.minY + scrollView.contentInsetTop)
            let end = horizontal ? frame.maxX - viewport.maxX : frame.maxY - (viewport.maxY - scrollView.contentInsetBottom)
            if start < 0 { scroll(scrollView, start - revealMargin) }
            else if end > 0 { scroll(scrollView, end + revealMargin) }
        }
    }

    public static func ring(around e: Element, in runtime: LoomRustSession, drawn: ((Element) -> CGRect)? = nil) -> (frame: CGRect, radius: CGFloat)? {
        let place = drawn ?? focusFrame
        let frame = place(e)
        var ring = frame.insetBy(dx: -3, dy: -3)
        let radius = max(4, min(e.style.cornerRadius + 3, ring.height / 2))
        var top = e
        while !top.style.hidden, let ancestor = top.parent {
            if ancestor.kind.isScroll {
                let viewport = place(ancestor)
                guard viewport.intersects(frame) else { return nil }
                ring = ring.intersection(viewport.insetBy(dx: -3, dy: -3))
            }
            top = ancestor
        }
        return top === runtime.root && !top.style.hidden ? (ring, radius) : nil
    }
}
