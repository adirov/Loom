public struct LoomTabGroupElements {
    public let group: Element
    public let container: Element
    public let items: [Element]

    public init?(_ id: String, in root: Element) {
        guard let group = root.descendant(id: id), !group.style.hidden else { return nil }
        self.group = group
        container = group.descendant(id: id + ".items") ?? group
        var items: [Element] = []
        Self.collect(id + ".item.", in: container, into: &items)
        self.items = items
    }

    public static func exposed(in group: Element, hasPagers: Bool, where exposes: (Element) -> Bool) -> [Element] {
        var found: [Element] = []
        func visit(_ e: Element) {
            if e.style.hidden || e.style.accessibilityRole == "none" { return }
            if exposes(e) {
                found.append(e)
            } else if hasPagers, e.isPager {
                for page in e.layoutChildren where page.rendered { visit(page) }
            } else {
                visitChildren(of: e)
            }
        }
        func visitChildren(of e: Element) {
            for c in e.children where e.hostsChosenAlternative(c) { visit(c) }
        }
        visitChildren(of: group)
        return found
    }

    public static func icons(_ id: String, in items: [Element]) -> [Element] {
        var icons: [Element] = []
        for item in items { collect(id + ".icon.", in: item, into: &icons) }
        return icons
    }

    private static func collect(_ prefix: String, in root: Element, into items: inout [Element]) {
        for c in root.children {
            if c.style.id.hasPrefix(prefix) { items.append(c) } else { collect(prefix, in: c, into: &items) }
        }
    }
}

extension Element {
    public var hasSegmentsDescendant: Bool {
        children.contains { $0.kind == .segments || $0.hasSegmentsDescendant }
    }
}
