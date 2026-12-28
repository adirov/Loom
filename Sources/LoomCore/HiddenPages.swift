extension Element {
    func showsPage(_ page: Element) -> Bool {
        if pageAttached(page) { return true }
        let shown = pagerShown
        guard shown >= 0 else { return false }
        let pages = layoutChildren
        return shown < pages.count && pages[shown] === page
    }

    public var isOnShownPage: Bool {
        var node = self
        while let parent = node.layoutParent {
            if parent.isPager, !parent.showsPage(node) { return false }
            node = parent
        }
        return true
    }

    public var hiddenPage: Element? {
        var node = self
        while let parent = node.layoutParent {
            if parent.isPager, !parent.measuresPages, !parent.showsPage(node) { return node }
            node = parent
        }
        return nil
    }

    var topmostParent: Element {
        var node = self
        while let parent = node.parent { node = parent }
        return node
    }

    private var scrollsRows: Bool { kind.isScroll || kind == .list || kind == .hlist }

    func isScrolled(inside container: Element) -> Bool {
        var node: Element? = self
        while let e = node, e !== container {
            if e.scrollsRows { return true }
            node = e.parent
        }
        return false
    }

    func releaseHeldLayout() {
        layoutHeld = false
        var ancestor = parent
        while let e = ancestor {
            e.measuredFor = nil
            e.subtreeNeedsLayout = true
            e.touched = true
            e.cullPlain = 0
            ancestor = e.parent
        }
    }

    var isConcealed: Bool {
        var node: Element? = self
        while let current = node {
            if current.style.hidden { return true }
            node = current.parent
        }
        return isInactiveAlternative
    }
}
