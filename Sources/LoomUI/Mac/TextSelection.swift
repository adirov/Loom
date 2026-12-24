import Foundation
import LoomCore
import LoomCoreAnimationCA

extension LoomView {
    static var systemSelectionColors: (active: LoomColor, inactive: LoomColor) { (LoomSelectionColors.system, LoomSelectionColors.inactive) }

    func laidOutText(_ e: Element) -> TextBox? { e.textLayout as? TextBox }

    func showTextSelection(insteadOf previous: Element?) {
        renderer.selectionHolder = textSelection.element
        LoomLayerTransaction.begin(animated: false)
        defer { LoomLayerTransaction.commit() }
        if let previous = previous, previous !== textSelection.element {
            (previous.renderObject as? TextLayer)?.selection = nil
        }
        if let e = textSelection.element {
            (e.renderObject as? TextLayer)?.selection = (textSelection.range, selectionColor(for: e))
        }
    }

    func refreshSelectionColor() {
        guard textSelectionPermitted else { clearTextSelection(); return }
        guard let e = textSelection.element else { return }
        (e.renderObject as? TextLayer)?.selection = (textSelection.range, selectionColor(for: e))
    }

    func observeKeyWindow(_ window: LoomHostWindow?) {
        LoomWindowActivity.follow(window, insteadOf: textSelection.observedWindow, for: self)
        textSelection.observedWindow = window
        guard window != nil else { return }
        refreshSpoilerPlayback()
        syncInactivePause()
        syncWindowMaterials()
    }

    func windowKeyChanged() {
        refreshSelectionColor()
        refreshSpoilerPlayback()
        syncInactivePause()
        syncWindowMaterials()
    }

    var freezesWindowParticles: Bool {
        guard let window else { return true }
        let foreground = window.isKeyWindow || !window.canBecomeKey
        let shown = (LoomFrameClock.assumeVisible || window.occlusionState.contains(.visible)) && !window.isMiniaturized
        return !(foreground && shown)
    }

    func refreshSpoilerPlayback() {
        renderer.dustFrozen = freezesWindowParticles
        refreshInlinePlayback()
    }

    var showsHostedLayers: Bool {
        guard let window, !isHiddenOrHasHiddenAncestor else { return false }
        return LoomFrameClock.assumeVisible || window.occlusionState.contains(.visible)
    }

    func refreshInlinePlayback() {
        inlinePlaybackRuns &+= 1
        if renderer.tracksHostedGlass { refreshHostedGlass() }
        renderer.updateHostedVisibility()
        guard renderer.hasPlayableMedia else { return }
        guard let window, !isHiddenOrHasHiddenAncestor, let layer else {
            stopInlinePlayback()
            return
        }
        let windowVisible = LoomFrameClock.assumeVisible || window.occlusionState.contains(.visible)
        let foregroundWindow = LoomView.nativeEmojiPlayback
            ? (window.isKeyWindow || !window.canBecomeKey) && windowVisible
            : window.isKeyWindow
        let background = !foregroundWindow && renderer.playsInBackgroundWindow && windowVisible
        let playbackWindow = foregroundWindow || background
        renderer.backgroundPlayback = background
        guard playbackWindow || renderer.viewportPlaybackHosts.count > 0 else {
            stopInlinePlayback()
            return
        }
        let visible = visibleRect
        let attachedViewport = visible.isEmpty ? nil : layer.convert(visible, to: content)
        let scrolling = pacesHostedStartsWhileScrolling && renderer.hostedStartClock() - lastHostedScrollAt < LoomView.hostedStartHold
        let outrunsStarts = scrolling && hostedScrollSpeed * (LoomView.hostedStartDwell + LoomView.hostedStartLead) > max(visible.width, visible.height)
        renderer.hostedStartDwell = scrolling ? LoomView.hostedStartDwell : 0
        renderer.hostedScrollVelocity = scrolling ? hostedScrollVelocity : .zero
        renderer.hostedStartBudget = outrunsStarts ? 0 : scrolling ? LoomView.hostedStartsPerScrollPass : Int.max
        renderer.heldHostedStarts = false
        if !renderer.nativePlayback.isEmpty { updateNativePlayback(visible: playbackWindow ? visible : nil) }
        renderer.updateInlinePlayback(visible: playbackWindow ? attachedViewport : nil, attachedViewport: attachedViewport)
        if renderer.heldHostedStarts, !hostedStartRetryScheduled {
            hostedStartRetryScheduled = true
            DispatchQueue.main.asyncAfter(deadline: .now() + LoomView.hostedStartDwell + 0.02) { [weak self] in
                guard let self else { return }
                self.hostedStartRetryScheduled = false
                self.refreshInlinePlayback()
            }
        }
    }

    private func stopInlinePlayback() {
        renderer.backgroundPlayback = false
        if !renderer.nativePlayback.isEmpty { updateNativePlayback(visible: nil) }
        renderer.updateInlinePlayback(visible: nil)
    }

    func updateNativePlayback(visible: CGRect?) {
        let dwell = visible == nil ? 0 : renderer.hostedStartDwell
        let now = dwell > 0 ? renderer.hostedStartClock() : 0
        var budget = renderer.hostedStartBudget
        for (id, slot) in renderer.nativePlayback {
            guard let control = slot.control else {
                renderer.nativePlayback[id] = nil
                continue
            }
            var playable = false
            var leaves = false
            if let visible, !renderer.backgroundPlayback || control.playsInBackgroundWindow {
                let view = control.view
                if view.window != nil, !view.isHidden, view.superview != nil {
                    let rect = view.convert(view.bounds, to: self)
                    let area = slot.playing && dwell == 0 ? visible.insetBy(dx: -visible.width * 0.5, dy: -max(200, visible.height * 0.5)) : visible
                    playable = rect.intersects(area)
                    if playable, control.clipsToScrollViewport, let e = slot.element, let viewport = horizontalViewport(of: e) { playable = rect.intersects(viewport) }
                    if playable, dwell > 0, !slot.playing { leaves = renderer.leavesBeforeFirstFrame(rect, visible: visible) }
                }
            }
            if !playable { slot.visibleSince = 0 }
            guard playable != slot.playing else { continue }
            if playable && budget < Int.max {
                if slot.visibleSince == 0 { slot.visibleSince = now }
                guard now - slot.visibleSince >= dwell, budget > 0, !leaves else {
                    renderer.heldHostedStarts = true
                    continue
                }
                budget -= 1
            }
            slot.playing = playable
            control.setPlayable(playable)
        }
        renderer.hostedStartBudget = budget
    }

    private func horizontalViewport(of e: Element) -> CGRect? {
        var viewport: CGRect?
        var ancestor = e.parent
        while let x = ancestor {
            ancestor = x.parent
            guard x.kind == .hscroll, !x.style.pager, let rect = renderer.layerFrameInRoot(x) else { continue }
            viewport = viewport.map { $0.intersection(rect) } ?? rect
        }
        return viewport
    }

    func noteHostedScroll(_ offset: CGPoint) {
        guard offset != hostedScrollOffset else { return }
        let now = renderer.hostedStartClock()
        let elapsed = now - lastHostedScrollAt
        if let previous = hostedScrollOffset, elapsed < LoomView.hostedStartHold {
            let interval = max(CGFloat(elapsed), 0.004)
            let velocity = CGPoint(x: (offset.x - previous.x) / interval, y: (offset.y - previous.y) / interval)
            hostedScrollVelocity = CGPoint(x: (hostedScrollVelocity.x + velocity.x) / 2, y: (hostedScrollVelocity.y + velocity.y) / 2)
            hostedScrollSpeed = hypot(hostedScrollVelocity.x, hostedScrollVelocity.y)
        } else {
            hostedScrollVelocity = .zero
            hostedScrollSpeed = 0
        }
        hostedScrollOffset = offset
        lastHostedScrollAt = now
    }

    static let hostedStartHold: CFTimeInterval = 0.15
    static let hostedStartLead: CFTimeInterval = 0.2
    static let hostedStartDwell: CFTimeInterval = 0.08
    static let hostedStartsPerScrollPass = 4

    public static var nativeEmojiPlayback = ProcessInfo.processInfo.environment["TG_LOOM_NATIVE_EMOJI"] != "0"

    func refreshHostedGlass() {
        guard window != nil, !isHiddenOrHasHiddenAncestor, let layer else { return }
        let visible = visibleRect
        guard !visible.isEmpty else { return }
        renderer.updateHostedGlass(visible: layer.convert(visible, to: content))
    }

    func scheduleInlinePlayback() {
        inlinePlaybackScheduledRuns = inlinePlaybackRuns
        guard !inlinePlaybackScheduled else { return }
        inlinePlaybackScheduled = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.inlinePlaybackScheduled = false
            guard self.inlinePlaybackRuns == self.inlinePlaybackScheduledRuns else { return }
            self.refreshInlinePlayback()
        }
    }

    func spoiler(at p: CGPoint) -> TextLayer? {
        spoilerHit(at: p)?.layer
    }

    func spoilerHit(at p: CGPoint) -> (element: Element, layer: TextLayer)? {
        guard pointerCensus.contains(.markupText), let (e, local) = hitTextInteraction(at: p, matching: { $0.kind == .text && !$0.style.disabled && TextSystem.hasMarkup($0) }), let box = e.textLayout as? TextBox, !box.spoilers.isEmpty, let layer = e.renderObject as? TextLayer, !layer.revealed else { return nil }
        let o = TextLayer.origin(box, bounds: CGRect(origin: .zero, size: e.frame.size), inset: e.style.padding, align: e.style.textAlign)
        return box.spoiler(at: CGPoint(x: local.x - o.x, y: local.y - o.y)) ? (e, layer) : nil
    }

    func revealSpoiler(_ hit: (element: Element, layer: TextLayer)) {
        hit.layer.reveal()
        guard let (owner, action) = textActionHandler(hit.element) else { return }
        let size = hit.element.frame.size
        runtime.perform(action: action, on: owner, arguments: [
            .string("reveal"), .string("spoiler"), .null, .double(0), .double(0), .double(Double(size.width)), .double(Double(size.height))
        ])
    }

    public func concealsSpoiler(at point: CGPoint) -> Bool {
        spoiler(at: point) != nil
    }

    func textCursorName(at p: CGPoint) -> String? {
        if spoiler(at: p) != nil { return "pointingHand" }
        if let cursor = textActionCursorName(at: p) { return cursor }
        if link(at: p) != nil { return "pointingHand" }
        if lazyField(at: p) != nil { return "iBeam" }
        guard pointerCensus.contains(.selectableText), selectableText(at: p) != nil else { return nil }
        return "iBeam"
    }

    func textActionCursorName(at p: CGPoint) -> String? {
        guard let name = textActionHit(at: p)?.action.cursor else { return nil }
        return LoomHostCursor.named(name) == nil ? "pointingHand" : name
    }

    func elementCursorName(at p: CGPoint) -> String? {
        guard Self.buttonPointer || pointerCensus.contains(.cursor), let (e, local) = hit(runtime.root, p, {
            !$0.style.cursor.isEmpty || ($0.kind == .stepSlider && isInteractive($0)) ||
                (Self.buttonPointer && !$0.style.disabled && ($0.kind == .button || $0.style.onTap != nil) && $0.style.accessibilityRole != "none")
        }) else { return nil }
        if !e.style.cursor.isEmpty { return e.style.cursor }
        if e.kind != .stepSlider { return "pointingHand" }
        return (e.renderObject as? StepSliderLayer)?.stepRects.contains { $0.contains(local) } == true ? "pointingHand" : nil
    }

    @objc func copy(_ sender: Any?) {
        if documentTextInput?.performCommand(#selector(copy(_:)), sender: sender) == true { return }
        guard !copySelectedText(), let text = selectedText else { return }
        LoomHostPasteboard.copy(text)
    }
}
