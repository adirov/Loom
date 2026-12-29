public enum LoomTabGroupElements {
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
}
