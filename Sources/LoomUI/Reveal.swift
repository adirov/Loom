import LoomCore

extension LoomView: LoomPendingRevealHost {
    func rustRevealReady(_ id: String) -> Bool? {
        guard let page = rustPage, let ready = page.revealReady(id) else { return nil }
        if !ready, let pending = pendingReveal, pending.isMinimal, pending.listRevisions == nil { pending.listRevisions = page.revealLists() }
        return ready
    }
}

extension LoomView {
    public func pulseFocus(id: String, since: TimeInterval) {
        updateNow()
        rustPage?.pulse(id, since)
    }

    public func contentOffset(of id: String, in scroll: Element) -> CGFloat? {
        updateNow()
        return rustPage?.revealLocation(id, in: scroll).flatMap { $0.offset.isFinite ? CGFloat($0.offset) : nil }
    }

    @discardableResult
    public func reveal(id: String, animated: Bool = true, flash: Bool = true) -> Bool {
        cancelPendingMinimalReveal()
        updateNow()
        return rustPage?.reveal(id, nil, "", animated, flash) == true
    }

    func anchorDuringScale(_ row: Element, at center: CGFloat) {
        guard let scroll = LoomRevealFlashGeometry.scrollAncestor(row) else { return }
        let frame = absoluteFrame(row)
        let viewport = absoluteFrame(scroll)
        scroll.scrollOffset.y = LoomRevealRuntimePlan.anchoredScrollOffset(
            frameMidY: frame.midY, viewportMinY: viewport.minY, viewportMaxY: viewport.maxY, frameHeight: frame.height,
            insetTop: scroll.contentInsetTop, insetBottom: scroll.contentInsetBottom, currentOffset: scroll.scrollOffset.y,
            center: center, scale: renderer.scale, maxScrollOffset: scroll.maxScrollOffset
        )
    }

    func revealMinimally(id: String, edge: LoomRevealEdge, previous: String?) {
        updateNow()
        _ = rustPage?.reveal(id, edge, previous ?? "", true, false)
    }
}
