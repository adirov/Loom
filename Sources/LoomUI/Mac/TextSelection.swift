import CLoomBridge
import Foundation
import LoomCore
import LoomCoreAnimationCA

extension TextBox {
    func selectedSpans(_ range: NSRange) -> LoomRichText? {
        if loomRustControls { return loom_selection_context(-1, -1, hostSpans != nil, false).useHost ? hostSpans?.rich.slice(range) : key.selectedSpans(range, of: string) }
        if let hostSpans { return hostSpans.rich.slice(range) }; return key.selectedSpans(range, of: string)
    }
    var copied: LoomCopiedText { LoomCopiedText(string: string, isHosted: key.host != nil, attributed: attributed, spans: selectedSpans) }
}

final class LoomTextSelection {
    weak var element: Element?, anchorElement: Element?
    var range = LoomTextSelectionRules.none, string: NSString = ""
    var anchor: CGPoint?, downLocation: CGPoint?
    weak var observedWindow: LoomHostWindow?

    var hasSelection: Bool { loomRustControls ? loom_selection_active(element != nil, range.location) : element != nil && range.location != NSNotFound }
}

extension LoomView {
    func textBox(_ e: Element) -> TextBox? {
        guard loomRustControls ? loom_selection_box(e.kind == .text, e.style.hidden) : (e.kind == .text && !e.style.hidden) else { return nil }
        guard e.textLayout == nil, LoomSwiftTrial.enabled, rustDeferredLayout, rustPage?.isLive == true, e.frame.width > 0 else { return e.textLayout as? TextBox }
        return textSystem.box(e, maxWidth: max(0, e.frame.width - e.style.padding.horizontal))
    }

    func textPoint(_ e: Element, _ box: TextBox, root p: CGPoint) -> CGPoint {
        let local = drawnPoint(p, in: e) ?? CGPoint(x: -CGFloat.greatestFiniteMagnitude, y: -CGFloat.greatestFiniteMagnitude)
        return textPoint(e, box, local: local)
    }

    private func textPoint(_ e: Element, _ box: TextBox, local: CGPoint) -> CGPoint {
        let inset = e.style.padding, content = CGRect(x: inset.leading, y: inset.top, width: e.frame.width - inset.horizontal, height: e.frame.height - inset.vertical)
        let origin = LoomTextSelectionRules.origin(of: box.size, in: content, align: e.style.textAlign)
        if loomRustControls { let p = loom_selection_local(local.x, local.y, origin.x, origin.y); return CGPoint(x: p.x, y: p.y) }
        return CGPoint(x: local.x - origin.x, y: local.y - origin.y)
    }

    func selectableText(at p: CGPoint) -> (Element, TextBox, CGPoint)? {
        let e: Element, box: TextBox, local: CGPoint
        if activeTextInteractionOccluder() == nil, hitTestDepthContainerID == nil, let hit = rustPage?.text(at: projectedPoint(fromView: p)),
           hit.element.style.selectable, let layout = textBox(hit.element) {
            (e, box, local) = (hit.element, layout, textPoint(hit.element, layout, local: hit.local))
        } else {
            guard let (target, _) = hitTextInteraction(at: p, matching: { $0.kind == .text && $0.style.selectable }), let layout = textBox(target) else { return nil }
            (e, box, local) = (target, layout, textPoint(target, layout, root: p))
        }
        guard loomRustControls ? loom_selection_hit(local.x, local.y, box.size.width, box.size.height)
            : (local.x >= 0 && local.y >= 0 && local.x <= box.size.width && local.y <= box.size.height) else { return nil }
        return (e, box, local)
    }

    var activeTextSelection: (element: Element, range: NSRange)? {
        textSelection.hasSelection ? textSelection.element.map { ($0, textSelection.range) } : nil
    }

    var selectionContext: LoomSelectionContext { loom_selection_context((permitsTextSelection?()).map { $0 ? 1 : 0 } ?? -1, -1, false, textSelection.element != nil || textSelection.anchorElement != nil) }
    func selectionColor(for element: Element) -> CGColor {
        if loomRustControls ? loom_selection_context(-1, window.map { $0.isKeyWindow ? 1 : 0 } ?? -1, false, false).inactive : window?.isKeyWindow == false { return LoomSelectionColors.inactive }
        return textSelectionColor?(element) ?? theme.colorOrNil(.token("selection")) ?? theme.color(.token("accent"), default: "accent").copy(alpha: 0.3) ?? LoomSelectionColors.system
    }

    public func setTextSelection(_ e: Element?, _ range: NSRange) {
        let previous = textSelection.element
        if loomRustControls {
            let action = loom_selection_set(e != nil, textSelectionPermitted, range.location, range.length, e.flatMap { textBox($0)?.string.length } ?? -1)
            guard action != 0 else { return }
            textSelection.element = action == 1 ? nil : e
        } else {
            guard e == nil || textSelectionPermitted else { return }
            if let e, range.location != NSNotFound { guard let box = textBox(e), LoomTextSelectionRules.holds(range, length: box.string.length) else { return } }
            textSelection.element = range.location == NSNotFound ? nil : e
        }
        textSelection.range = textSelection.element == nil ? LoomTextSelectionRules.none : range
        textSelection.string = textSelection.element.flatMap { textBox($0)?.string } ?? ""
        if let page = rustPage, page.isLive { return page.showSelection() }
        renderer.selectionHolder = textSelection.element
        defer { rustPage?.showSelection() }
        LoomLayerTransaction.begin(animated: false)
        defer { LoomLayerTransaction.commit() }
        if let previous, previous !== textSelection.element { (previous.renderObject as? TextLayer)?.selection = nil }
        if let e = textSelection.element { (e.renderObject as? TextLayer)?.selection = (textSelection.range, selectionColor(for: e)) }
    }

    func dropStaleTextSelection() {
        let box = textSelection.element?.textLayout as? TextBox
        guard loomRustControls ? loom_selection_stale(box != nil, box?.string.isEqual(textSelection.string) == true)
            : box?.string.isEqual(textSelection.string) == false else { return }
        setTextSelection(nil, LoomTextSelectionRules.none)
    }

    func preservesSelection(on target: Element) -> Bool {
        guard let preserve = preservesTextSelectionOnPress, let element = textSelection.element, hasTextSelection(in: element) else { return false }
        return preserve(element, target)
    }

    public func clearTextSelection(in element: Element) {
        guard loomRustControls ? loom_selection_clear(textSelection.element === element, textSelection.anchorElement === element) : textSelection.element === element || textSelection.anchorElement === element else { return }
        clearTextSelection()
    }

    public func clearTextSelection() {
        (textSelection.anchor, textSelection.anchorElement) = (nil, nil)
        if loomRustControls ? textSelection.hasSelection : textSelection.element != nil { setTextSelection(nil, LoomTextSelectionRules.none) }
    }

    func refreshSelectionColor() {
        guard textSelectionPermitted else { clearTextSelection(); return }
        guard let e = textSelection.element else { return }
        if let page = rustPage, page.isLive { return page.showSelection() }
        (e.renderObject as? TextLayer)?.selection = (textSelection.range, selectionColor(for: e))
        rustPage?.showSelection()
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

    func selectionMouseDown(_ event: LoomInputEvent, _ p: CGPoint) -> Bool {
        guard textSelectionPermitted else { clearTextSelection(); return false }
        let shift = event.eventModifiers.contains(.shift), native = usesNativeParagraphTextInteraction
        if loomRustControls ? loom_selection_press(event.clickCount, shift, native, false, false).clear : !shift { clearTextSelection() }
        guard let (e, box, local) = selectableText(at: p) else { return false }
        let press = loomRustControls ? loom_selection_press(event.clickCount, shift, native, e.style.disabled, e.style.selectWhole) : nil
        guard press?.enabled ?? (!native || !e.style.disabled) else { return false }
        let line = box.findIndex(local)
        guard line != -1, !box.isOutsideText(local, line: line, nativeParagraph: usesNativeParagraphTextInteraction) else { return false }
        if press?.respond ?? (!native || !shift) { window?.makeFirstResponder(self) }
        if press?.anchor ?? !shift { (textSelection.anchorElement, textSelection.anchor, textSelection.downLocation) = (e, local, event.locationInWindow) }
        return true
    }

    func selectionMouseDragged(_ event: LoomInputEvent) -> Bool {
        guard textSelectionPermitted else { clearTextSelection(); return false }
        guard let e = textSelection.anchorElement, let anchor = textSelection.anchor, let box = textBox(e) else { return false }
        if let down = textSelection.downLocation {
            if LoomTextSelectionRules.isStillPressed(from: down, to: event.locationInWindow) { return true }
            textSelection.downLocation = nil
        }
        let current = textPoint(e, box, root: convert(event.locationInWindow, from: nil))
        let drag = loomRustControls ? loom_selection_press(event.clickCount, false, usesNativeParagraphTextInteraction, e.style.disabled, e.style.selectWhole) : nil
        if drag?.whole ?? (event.clickCount == 2 && e.style.selectWhole) { setTextSelection(e, NSRange(location: 0, length: box.string.length)) }
        else { setTextSelection(e, box.selectedRange(start: anchor, current: current, byWord: drag?.words ?? (event.clickCount == 2))) }
        return true
    }

    func selectionMouseUp(_ event: LoomInputEvent) -> Bool {
        guard textSelectionPermitted else { clearTextSelection(); return false }
        let p = convert(event.locationInWindow, from: nil), shift = event.eventModifiers.contains(.shift)
        let anchored = textSelection.anchorElement, pressed = textSelection.anchor
        (textSelection.anchor, textSelection.anchorElement, textSelection.downLocation) = (nil, nil, nil)
        let release = loomRustControls ? loom_selection_release(event.clickCount, shift, usesNativeParagraphTextInteraction, anchored != nil,
            pressed != nil, textSelection.element === anchored, textSelection.range.length, textSelection.hasSelection) : nil
        if release?.multiple ?? (event.clickCount >= 2),
           let e = anchored ?? ((release?.seek ?? usesNativeParagraphTextInteraction) ? selectableText(at: p)?.0 : nil),
           let box = textBox(e) {
            let local = textPoint(e, box, root: p)
            if release?.compare ?? (event.clickCount == 2 && textSelection.element === e && textSelection.range.length > 0), let pressed,
               box.wordRange(at: pressed, nativeParagraph: usesNativeParagraphTextInteraction) != box.wordRange(at: local, nativeParagraph: usesNativeParagraphTextInteraction) { return true }
            let unit = LoomTextPress.unit(clicks: event.clickCount, selectsWhole: e.style.selectWhole)
            let range = unit == .paragraph ? box.paragraphRange(at: local, nativeParagraph: usesNativeParagraphTextInteraction) :
                (unit == .whole ? NSRange(location: 0, length: box.string.length) : box.wordRange(at: local, nativeParagraph: usesNativeParagraphTextInteraction))
            if let range = range { setTextSelection(e, range) }
            return true
        }
        if release?.extend ?? (event.clickCount == 1 && shift && textSelection.hasSelection), let e = textSelection.element, let box = textBox(e) {
            if anchored == nil, isTextInteractionOccluded(at: p, matching: { $0 === e }) { return false }
            let index = box.findCharacterIndex(textPoint(e, box, root: p), nativeParagraph: usesNativeParagraphTextInteraction, allowsEnd: true)
            let range = textSelection.range
            setTextSelection(e, NSRange(LoomTextPress.extended(range.location..<NSMaxRange(range), to: index)))
            return true
        }
        return release?.handled ?? (textSelection.hasSelection || anchored != nil)
    }

    var freezesWindowParticles: Bool {
        guard let window else { return true }
        let shown = (LoomFrameClock.assumeVisible || window.occlusionState.contains(.visible)) && !window.isMiniaturized
        return !(window.isForeground && shown)
    }

    func refreshSpoilerPlayback() {
        renderer.dustFrozen = freezesWindowParticles
        refreshInlinePlayback()
    }

    var showsHostedLayers: Bool {
        guard let window, !isHiddenOrHasHiddenAncestor else { return false }
        return LoomFrameClock.assumeVisible || window.occlusionState.contains(.visible)
    }

    func refreshParticlePlayback() {
        guard let emitters = renderer.particleEmitters, emitters.count > 0, let root = layer else { return }
        let visible = playbackActive && !freezesWindowParticles && !isHiddenOrHasHiddenAncestor && window?.isVisible == true ? visibleRect : .null
        for emitter in emitters.allObjects {
            var area = visible
            var layer: CALayer? = emitter
            while let current = layer, current !== root, !area.isEmpty {
                if current.isHidden || current.opacity == 0 { break }
                if current === emitter || current.masksToBounds { area = area.intersection(current.convert(current.bounds, to: root)) }
                layer = current.superlayer
            }
            SpoilerDust.freeze(emitter, layer !== root || area.isEmpty)
        }
    }

    func refreshInlinePlayback() {
        refreshParticlePlayback()
        inlinePlaybackRuns &+= 1
        if renderer.tracksHostedGlass { refreshHostedGlass() }
        renderer.updateHostedVisibility()
        guard renderer.hasPlayableMedia else { return }
        guard let window, !isHiddenOrHasHiddenAncestor, let layer else {
            stopInlinePlayback()
            return
        }
        let windowVisible = LoomFrameClock.assumeVisible || window.occlusionState.contains(.visible)
        let isCovered = LoomDocumentModal.covers(self)
        let foregroundWindow = window.isForeground && windowVisible && !isCovered
        let background = !foregroundWindow && renderer.playsInBackgroundWindow && windowVisible
        let playbackWindow = foregroundWindow || background
        renderer.backgroundPlayback = background
        guard playbackWindow || !isCovered && renderer.viewportPlaybackHosts.count > 0 else {
            stopInlinePlayback()
            return
        }
        let visible = visibleRect
        let attachedViewport = visible.isEmpty ? nil : layer.convert(visible, to: content)
        let starts = hostedPace.starts(in: visible, at: renderer.hostedStartClock())
        renderer.hostedStartDwell = starts.dwell
        renderer.hostedScrollVelocity = hostedPace.velocity
        renderer.hostedStartBudget = starts.budget
        renderer.heldHostedStarts = false
        if !renderer.nativePlayback.isEmpty { updateNativePlayback(visible: playbackWindow ? visible : nil) }
        renderer.updateInlinePlayback(visible: playbackWindow ? attachedViewport : nil, attachedViewport: isCovered ? nil : attachedViewport)
        if renderer.heldHostedStarts, !hostedPace.retries {
            hostedPace.retries = true
            DispatchQueue.main.asyncAfter(deadline: .now() + LoomHostedPace.dwell + 0.02) { [weak self] in
                guard let self else { return }
                self.hostedPace.retries = false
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
        LoomTextActionHit(element: hit.element, index: 0, id: "spoiler", frame: CGRect(origin: .zero, size: hit.element.frame.size)).perform("reveal", in: runtime)
    }

    public func concealsSpoiler(at point: CGPoint) -> Bool {
        spoiler(at: point) != nil
    }

    func textCursorName(at p: CGPoint) -> String? {
        LoomPointerShape.overText(isConcealed: spoiler(at: p) != nil, action: textActionCursorName(at: p), isLink: link(at: p) != nil,
                                  isField: lazyField(at: p) != nil, isSelectable: pointerCensus.contains(.selectableText) && selectableText(at: p) != nil)
    }

    func textActionCursorName(at p: CGPoint) -> String? {
        LoomPointerShape.textAction(textActionHit(at: p)?.cursor)
    }

    func elementCursorName(at p: CGPoint) -> String? {
        guard Self.buttonPointer || pointerCensus.contains(.cursor), let (e, local) = hit(runtime.root, p, {
            LoomPointerShape.belongs(to: $0, pointsAtButtons: Self.buttonPointer, isInteractive: isInteractive)
        }) else { return nil }
        return LoomPointerShape.name(of: e, isOverStep: (e.renderObject as? StepSliderLayer)?.stepRects.contains { $0.contains(local) } == true)
    }

    var selectedPart: (element: Element, range: NSRange, text: LoomCopiedText)? {
        guard let range = selectedTextRange, let element = textSelection.element, let box = textBox(element), LoomTextSelectionRules.holds(range, length: box.string.length) else { return nil }
        return (element, range, box.copied)
    }

    @objc func copy(_ sender: Any?) {
        prepareInput(); if documentTextInput?.performCommand(#selector(copy(_:)), sender: sender) == true { return }
        if !copySelectedText(), let text = selectedText { LoomHostPasteboard.copy(text) }
    }
}
