import LoomCore

extension LoomView: LoomPendingRevealHost {
    func rustRevealReady(_ id: String) -> Bool? { loomRustControls ? rustPage?.revealReady(id) : nil }
}

extension LoomView {
    static var revealSerial = 0

    public func pulseFocus(id: String, since: TimeInterval) {
        if loomRustControls, let page = rustPage, page.isLive { updateNow(); return page.pulse(id, since) }
        wakeSwiftLayout(id: id)
        if hasPendingUpdate { updateNow() }
        guard let row = element(id: id) else { return }
        drawForItself(row)
        guard let layer = row.renderObject as? LoomLayer else { return }
        LoomRevealMotion.pulse(layer, since: since)
    }

    public func contentOffset(of id: String, in scroll: Element) -> CGFloat? {
        if loomRustControls, let page = rustPage, page.isLive { updateNow(); return page.revealLocation(id, in: scroll).flatMap { $0.offset.isFinite ? CGFloat($0.offset) : nil } }
        wakeSwiftLayout(id: id)
        guard let row = LoomRevealRow.find({ scroll.descendant(id: id) }, make: { runtime.realizeRow(withId: id) != nil }, update: { updateNow() }) else { return nil }
        return LoomRevealRuntimePlan.revealContentOffset(rowMinY: absoluteFrame(row).minY, scrollMinY: absoluteFrame(scroll).minY, scrollOffsetY: scroll.scrollOffset.y)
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
        if loomRustControls, let page = rustPage, page.isLive { updateNow(); _ = page.reveal(id, edge, previous ?? "", true, false); return }
        withSwiftScrollSync {
            updateForMinimalReveal()
            guard let row = element(id: id), let scroll = LoomMinimalRevealAlignment.scroll(hiding: row) else { return }

            if let previous, element(id: previous) == nil, runtime.realizeRow(withId: previous) != nil { updateNow() }
            let previousRow = previous.flatMap { element(id: $0) }
            let layer = scroll.renderObject as? ScrollLayer
            let startPosition = layer?.content.position.y ?? 0, presented = layer.map { scroll.scrollOffset.y + $0.residualOffsetY() }
            let alignment = LoomMinimalRevealAlignment(row: row, scroll: scroll, edge: edge, previous: previousRow, presentedOffset: presented)
            guard let target = alignment.nextOffset else { return }

            layer?.cancelReveal(keepMotion: true)
            releaseHeldPositionForNavigation(scroll)
            navigateScroll(scroll, by: target - scroll.scrollOffset.y, aligning: alignment)
            guard let layer, layer.minimalRevealActive, let start = alignment.animationStart() else { return }
            let settledTarget = scroll.scrollOffset.y
            animateReveal(in: scroll, layer: layer, target: settledTarget, fromPosition: LoomRevealRuntimePlan.startPosition(near: start.near, currentPositionY: startPosition, fromOffset: start.offset), near: start.near)
        }
    }

    private func animateReveal(in scroll: Element, layer: ScrollLayer, target: CGFloat, fromPosition p0: CGFloat, near: Bool) {
        LoomView.revealSerial &+= 1
        layer.installReveal(from: p0, to: target, near: near, serial: LoomView.revealSerial) { [weak self, weak scroll] in
            guard let self, let scroll else { return }
            self.applyScroll(scroll)
        }
    }
}
