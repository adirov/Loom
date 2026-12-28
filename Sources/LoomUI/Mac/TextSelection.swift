import CLoomBridge
import Foundation
import LoomBridge
import LoomCore
import LoomCoreAnimationCA

extension TextBox {
    func selectedSpans(_ range: NSRange) -> LoomRichText? {
        loom_selection_context(-1, -1, hostSpans != nil, false).useHost ? hostSpans?.rich.slice(range) : key.selectedSpans(range, of: string)
    }
    var copied: LoomCopiedText { LoomCopiedText(string: string, isHosted: key.host != nil, attributed: attributed, spans: selectedSpans) }
}

final class LoomTextSelection {
    weak var element: Element?, anchorElement: Element?
    var range = LoomTextSelectionRules.none, string: NSString = ""
    var anchor: CGPoint?, downLocation: CGPoint?
    weak var observedWindow: LoomHostWindow?

    var hasSelection: Bool { loom_selection_active(element != nil, range.location) }
}

extension LoomView {
    func textBox(_ e: Element) -> TextBox? {
        guard loom_selection_box(e.kind == .text, e.style.hidden) else { return nil }
        guard rustDeferredLayout, rustPage?.isLive == true else { return e.textLayout as? TextBox }
        if rustPage?.ownsText(e) == true { return textSystem.box(e, maxWidth: e.frame.width) }
        if e.frame.width <= 0 { _ = placesFromPage() }
        guard e.frame.width > 0 else { return nil }
        if let session = runtime.pageSession as? LoomRustSession, let handle = session.handle {
            let request = LoomRustPacket(.list([.string("textLeaf"), .int(Int(e.node)), .string(e.style.id), .int(e.locals.last?.asInt ?? -1)])).bytes
            guard let bytes = try? loom_page_observe(handle.id, request, request.count).bytes() else { return nil }
            var reader = LoomRustReader(bytes), style = Style()
            guard let width = reader.double(), let leaf = reader.readLeaf(into: &style) else { return nil }
            return textSystem.box(style, font: leaf.font, foreground: leaf.foreground, maxWidth: width)
        }
        return textSystem.box(e, maxWidth: max(0, e.frame.width - e.style.padding.horizontal))
    }

    func textPoint(_ e: Element, _ box: TextBox, root p: CGPoint) -> CGPoint {
        let local = drawnPoint(p, in: e) ?? CGPoint(x: -CGFloat.greatestFiniteMagnitude, y: -CGFloat.greatestFiniteMagnitude)
        return textPoint(e, box, local: local)
    }

    func textPoint(_ e: Element, _ box: TextBox, local: CGPoint) -> CGPoint {
        let inset = e.style.padding, content = CGRect(x: inset.leading, y: inset.top, width: e.frame.width - inset.horizontal, height: e.frame.height - inset.vertical)
        let origin = LoomTextSelectionRules.origin(of: box.size, in: content, align: e.style.textAlign)
        let point = loom_selection_local(local.x, local.y, origin.x, origin.y)
        return CGPoint(x: point.x, y: point.y)
    }

    func hitTextBox(at p: CGPoint, matching accepts: (Element) -> Bool) -> (Element, TextBox, CGPoint)? {
        if activeTextInteractionOccluder() == nil, hitTestDepthContainerID == nil, let hit = rustPage?.text(at: projectedPoint(fromView: p)), accepts(hit.element), let box = textBox(hit.element) {
            return (hit.element, box, textPoint(hit.element, box, local: hit.local))
        }
        if rustDeferredLayout, rustOnly { return nil }
        if rustDeferredLayout { _ = placesFromPage() }
        guard let (e, _) = hitTextInteraction(at: p, matching: { $0.kind == .text && accepts($0) }), let box = textBox(e) else { return nil }
        return (e, box, textPoint(e, box, root: p))
    }

    func selectableText(at p: CGPoint) -> (Element, TextBox, CGPoint)? {
        guard let hit = hitTextBox(at: p, matching: { $0.style.selectable }), loom_selection_hit(hit.2.x, hit.2.y, hit.1.size.width, hit.1.size.height) else { return nil }
        return hit
    }

    var activeTextSelection: (element: Element, range: NSRange)? {
        if rustDeferredLayout, textSelection.hasSelection { dropStaleTextSelection() }
        return textSelection.hasSelection ? textSelection.element.map { ($0, textSelection.range) } : nil
    }

    var selectionContext: LoomSelectionContext { loom_selection_context((permitsTextSelection?()).map { $0 ? 1 : 0 } ?? -1, -1, false, textSelection.element != nil || textSelection.anchorElement != nil) }
    func selectionColor(for element: Element) -> CGColor {
        if loom_selection_context(-1, window.map { $0.isKeyWindow ? 1 : 0 } ?? -1, false, false).inactive { return LoomSelectionColors.inactive }
        return textSelectionColor?(element) ?? theme.colorOrNil(.token("selection")) ?? theme.color(.token("accent"), default: "accent").copy(alpha: 0.3) ?? LoomSelectionColors.system
    }

    public func setTextSelection(_ e: Element?, _ range: NSRange) {
        let previous = textSelection.element, text = e.flatMap { textBox($0)?.string }
        let action = loom_selection_set(e != nil, textSelectionPermitted, range.location, range.length, text?.length ?? -1)
        guard action != 0 else { return }
        textSelection.element = action == 1 ? nil : e
        textSelection.range = action == 1 ? LoomTextSelectionRules.none : range
        textSelection.string = action == 1 ? "" : text ?? ""
        showTextSelection(replacing: previous)
    }

    private func showTextSelection(replacing previous: Element?) {
        #if !LOOM_NO_SWIFT_ENGINE
        if rustPage?.isLive != true {
            renderer.selectionHolder = textSelection.element
            LoomLayerTransaction.begin(animated: false)
            defer { LoomLayerTransaction.commit() }
            if let previous, previous !== textSelection.element { (previous.renderObject as? TextLayer)?.selection = nil }
            if let e = textSelection.element { (e.renderObject as? TextLayer)?.selection = (textSelection.range, selectionColor(for: e)) }
        }
        #endif
        rustPage?.showSelection()
    }

    func dropStaleTextSelection() {
        let box = textSelection.element.flatMap { textBox($0) }
        guard loom_selection_stale(box != nil, box?.string.isEqual(textSelection.string) == true) else { return }
        setTextSelection(nil, LoomTextSelectionRules.none)
    }

    func preservesSelection(on target: Element) -> Bool {
        guard let preserve = preservesTextSelectionOnPress, let element = textSelection.element, hasTextSelection(in: element) else { return false }
        return preserve(element, target)
    }

    public func clearTextSelection(in element: Element) {
        guard loom_selection_clear(textSelection.element === element, textSelection.anchorElement === element) else { return }
        clearTextSelection()
    }

    public func clearTextSelection() {
        (textSelection.anchor, textSelection.anchorElement) = (nil, nil)
        if textSelection.hasSelection { setTextSelection(nil, LoomTextSelectionRules.none) }
    }

    func refreshSelectionColor() {
        guard textSelectionPermitted else { clearTextSelection(); return }
        if textSelection.element != nil { showTextSelection(replacing: nil) }
    }

    func observeKeyWindow(_ window: LoomHostWindow?) {
        LoomWindowActivity.follow(window, insteadOf: textSelection.observedWindow, for: self)
        textSelection.observedWindow = window
        if window != nil { refreshWindowPlayback() }
    }

    func windowKeyChanged() { refreshSelectionColor(); refreshWindowPlayback() }

    private func refreshWindowPlayback() {
        refreshSpoilerPlayback()
        syncInactivePause()
        syncWindowMaterials()
    }

    func selectionMouseDown(_ event: LoomInputEvent, _ p: CGPoint) -> Bool {
        guard textSelectionPermitted else { clearTextSelection(); return false }
        let shift = event.eventModifiers.contains(.shift), native = usesNativeParagraphTextInteraction
        if loom_selection_press(event.clickCount, shift, native, false, false).clear { clearTextSelection() }
        guard let (e, box, local) = selectableText(at: p) else { return false }
        let press = loom_selection_press(event.clickCount, shift, native, e.style.disabled, e.style.selectWhole)
        guard press.enabled else { return false }
        let line = box.findIndex(local)
        guard line != -1, !box.isOutsideText(local, line: line, nativeParagraph: usesNativeParagraphTextInteraction) else { return false }
        if press.respond { window?.makeFirstResponder(self) }
        if press.anchor { (textSelection.anchorElement, textSelection.anchor, textSelection.downLocation) = (e, local, event.locationInWindow) }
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
        let drag = loom_selection_press(event.clickCount, false, usesNativeParagraphTextInteraction, e.style.disabled, e.style.selectWhole)
        if drag.whole { setTextSelection(e, NSRange(location: 0, length: box.string.length)) }
        else { setTextSelection(e, box.selectedRange(start: anchor, current: current, byWord: drag.words)) }
        return true
    }

    func selectionMouseUp(_ event: LoomInputEvent) -> Bool {
        guard textSelectionPermitted else { clearTextSelection(); return false }
        let p = convert(event.locationInWindow, from: nil), shift = event.eventModifiers.contains(.shift)
        let anchored = textSelection.anchorElement, pressed = textSelection.anchor
        (textSelection.anchor, textSelection.anchorElement, textSelection.downLocation) = (nil, nil, nil)
        let release = loom_selection_release(event.clickCount, shift, usesNativeParagraphTextInteraction, anchored != nil,
            pressed != nil, textSelection.element === anchored, textSelection.range.length, textSelection.hasSelection)
        if release.multiple,
           let e = anchored ?? (release.seek ? selectableText(at: p)?.0 : nil),
           let box = textBox(e) {
            let local = textPoint(e, box, root: p)
            if release.compare, let pressed,
               box.wordRange(at: pressed, nativeParagraph: usesNativeParagraphTextInteraction) != box.wordRange(at: local, nativeParagraph: usesNativeParagraphTextInteraction) { return true }
            let unit = LoomTextPress.unit(clicks: event.clickCount, selectsWhole: e.style.selectWhole)
            let range = unit == .paragraph ? box.paragraphRange(at: local, nativeParagraph: usesNativeParagraphTextInteraction) :
                (unit == .whole ? NSRange(location: 0, length: box.string.length) : box.wordRange(at: local, nativeParagraph: usesNativeParagraphTextInteraction))
            if let range = range { setTextSelection(e, range) }
            return true
        }
        if release.extend, let e = textSelection.element, let box = textBox(e) {
            if anchored == nil, isTextInteractionOccluded(at: p, matching: { $0 === e }) { return false }
            let index = box.findCharacterIndex(textPoint(e, box, root: p), nativeParagraph: usesNativeParagraphTextInteraction, allowsEnd: true)
            let range = textSelection.range
            setTextSelection(e, NSRange(LoomTextPress.extended(range.location..<NSMaxRange(range), to: index)))
            return true
        }
        return release.handled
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
        guard let window, !isHiddenOrHasHiddenAncestor, let layer else { return stopInlinePlayback() }
        let visibleWindow = LoomFrameClock.assumeVisible || window.occlusionState.contains(.visible)
        let playback = loom_text_playback(visibleWindow, window.isForeground, LoomDocumentModal.covers(self), renderer.playsInBackgroundWindow, renderer.viewportPlaybackHosts.count)
        guard playback.live else { return stopInlinePlayback() }
        renderer.backgroundPlayback = playback.background
        let visible = visibleRect
        let attachedViewport = visible.isEmpty ? nil : layer.convert(visible, to: content)
        let starts = hostedPace.starts(in: visible, at: renderer.hostedStartClock())
        (renderer.hostedStartDwell, renderer.hostedStartBudget) = (starts.dwell, starts.budget)
        renderer.hostedScrollVelocity = hostedPace.velocity
        renderer.heldHostedStarts = false
        if !renderer.nativePlayback.isEmpty { updateNativePlayback(visible: playback.visible ? visible : nil) }
        renderer.updateInlinePlayback(visible: playback.visible ? attachedViewport : nil, attachedViewport: playback.attached ? attachedViewport : nil)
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
            guard let control = slot.control else { renderer.nativePlayback[id] = nil; continue }
            var playable = false, leaves = false
            if let visible, !renderer.backgroundPlayback || control.playsInBackgroundWindow {
                let view = control.view
                if view.window != nil, !view.isHidden, view.superview != nil {
                    let rect = view.convert(view.bounds, to: self)
                    playable = rect.intersects(LoomHostedPlayback.area(visible, playing: slot.playing && dwell == 0))
                    if playable, control.clipsToScrollViewport, let e = slot.element, let viewport = horizontalViewport(of: e) { playable = rect.intersects(viewport) }
                    if playable, dwell > 0, !slot.playing { leaves = renderer.leavesBeforeFirstFrame(rect, visible: visible) }
                }
            }
            let next = loom_text_start(slot.playing, playable, leaves, slot.visibleSince, now, dwell, budget)
            (slot.visibleSince, budget) = (next.since, next.budget)
            if next.held { renderer.heldHostedStarts = true }
            guard next.changed else { continue }
            slot.playing = playable
            control.setPlayable(playable)
        }
        renderer.hostedStartBudget = budget
    }

    private func horizontalViewport(of e: Element) -> CGRect? {
        var viewport: CGRect?, ancestor = e.parent
        while let x = ancestor {
            ancestor = x.parent
            guard x.kind == .hscroll, !x.style.pager else { continue }
            guard let rect = rustPage?.isLive == true ? rustPage?.shownFrame(of: x).map(viewRect(fromProjection:)) : renderer.layerFrameInRoot(x) else { continue }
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

    func spoiler(at p: CGPoint) -> TextLayer? { spoilerHit(at: p)?.layer }

    func spoilerHit(at p: CGPoint) -> (element: Element, layer: TextLayer)? {
        guard pointerCensus.contains(.markupText), let (e, local) = hitTextInteraction(at: p, matching: { $0.kind == .text && !$0.style.disabled && TextSystem.hasMarkup($0) }), let box = e.textLayout as? TextBox, !box.spoilers.isEmpty, let layer = e.renderObject as? TextLayer, !layer.revealed else { return nil }
        let o = TextLayer.origin(box, bounds: CGRect(origin: .zero, size: e.frame.size), inset: e.style.padding, align: e.style.textAlign)
        return box.spoiler(at: CGPoint(x: local.x - o.x, y: local.y - o.y)) ? (e, layer) : nil
    }

    func revealSpoiler(_ hit: (element: Element, layer: TextLayer)) {
        hit.layer.reveal()
        LoomTextActionHit(element: hit.element, index: 0, id: "spoiler", frame: CGRect(origin: .zero, size: hit.element.frame.size)).perform("reveal", in: runtime)
    }

    public func concealsSpoiler(at point: CGPoint) -> Bool { rustOnly && rustDeferredLayout ? rustPage?.hits("concealed", at: point) != nil : spoiler(at: point) != nil }

    func textCursorName(at p: CGPoint) -> String? {
        LoomPointerShape.overText(isConcealed: spoiler(at: p) != nil, action: textActionCursorName(at: p), isLink: link(at: p) != nil,
                                  isField: lazyField(at: p) != nil, isSelectable: pointerCensus.contains(.selectableText) && selectableText(at: p) != nil)
    }

    func textActionCursorName(at p: CGPoint) -> String? { LoomPointerShape.textAction(textActionHit(at: p)?.cursor) }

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
