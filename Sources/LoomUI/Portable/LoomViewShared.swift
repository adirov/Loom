import CLoomBridge
import Foundation
import LoomCore
import LoomNavigation

public func delay(_ delay: Double, onQueue queue: DispatchQueue = .main, closure: @escaping () -> Void) {
    queue.asyncAfter(deadline: .now() + delay, execute: closure)
}

extension LoomSpinnerBinding {
    public static var presentToast: ((LoomHostWindow, Bool, @escaping () -> Void) -> (() -> Void)?)?
}

extension LoomView: LoomSecretFieldHost {}

public extension LoomView {
    static var isReplacingAppearance: Bool { LoomAppearance.isChanging }
    static func afterAppearanceChange(_ action: @escaping () -> Void) { LoomAppearance.afterChange(action) }
    static func replaceAppearance(_ changes: () -> Void) { LoomAppearance.change(changes) }

    static var busyLoadingText = "Loading"
    static var busyDoneText = "Done"
    static var buttonPointer = false
    static var buttonFeedback = false
    static var buttonHoverFallback = true
    package static var buttonFeedbackFlags: Int { buttonFeedback ? 16384 | (buttonHoverFallback ? 32768 : 0) : 0 }
    static var allowsPressScaling = true
    static var showsRedraws = LoomRedrawMarks.shownAtStart { didSet { if showsRedraws != oldValue { LoomRedrawMarks.show(showsRedraws) } } }
    static var glideActive: Bool { LoomTraceClock.glideActive }
    static let scrollTiming = LoomTiming.bezier(0.5, 1.0 + 0.4 / 3.0, 1, 1)

    var userActions: UInt64 { runtime.userActions }

    func startSources() {
        runtime.activateSources()
    }

    func cancelPendingAwaits() {
        runtime.cancelPendingAwaits()
    }

    func loomRuntime(_ runtime: LoomRuntime, emitted name: String, args: [Value]) {
        onEmit?(name, args)
    }

    @discardableResult
    func handle(_ name: String, _ arguments: [Value] = [], directInput: Bool = false) -> Bool {
        let handled = performHandling { runtime.handle(name, arguments, directInput: directInput) }
        if handled { updateNow() }
        return handled
    }

    func publish(_ name: String, _ value: Value) {
        if Thread.isMainThread {
            runtime.set(name, value)
        } else {
            publishTargetRuntime().publish(name, value)
        }
    }

    func install(libraries: LoomLibraries) {
        runtime.libraries = completedLibraries(libraries)
        updateNow()
    }

    func update(context: LoomUIContext, document: Document? = nil) {
        update(context: context, document: document, bindLazyRowResources: nil)
    }

    func update(context: LoomUIContext, document: Document?, bindLazyRowResources: ((LoomView) -> Void)?) {
        guard !runtime.isPreparingLazyRowResource, !isRetiringRuntime, !rowRetirement.holds((context, document, bindLazyRowResources)) else { return }
        let next = document ?? runtime.document
        if next == runtime.document {
            refreshContext(context, documentWasExplicit: document != nil)
        } else {
            replaceDocument(next, context: context, bindLazyRowResources: bindLazyRowResources)
        }
    }

    func performPresentationUpdate(_ changes: () -> Void) {
        guard presentationUpdate == nil else {
            changes()
            return
        }
        presentationUpdate = LoomPresentationUpdate()
        changes()
        guard let pending = presentationUpdate else { return }
        presentationUpdate = nil
        finishPresentationUpdate(pending)
    }

    func updateNow(quietAppears: Bool) {
        guard quietAppears else {
            updateNow()
            return
        }
        performQuietAppears { updateNow() }
    }

    func updateNow(preservingScrollOffsetOf scroll: Element) {
        preparePreservedScrollOffset(scroll)
        updateNow()
    }

    func setPlaybackActive(_ active: Bool) {
        guard playbackActive != active else { return }
        playbackActive = active
        if !active { releasePointerLock() }
        if active {
            runtime.activateSources()
        } else {
            runtime.suspendSources()
        }
        applyPlaybackActive(active)
    }

    func setScrollInsets(top: CGFloat, bottom: CGFloat) {
        scrollInsets = (top, bottom); if committed, applyScrollInsets() { forceUpdate() }
    }

    func invalidateMedia(_ matching: (String) -> Bool) {
        invalidateMediaSizes(childSlots.compactMap { matching($0.style.image) ? .string($0.style.image) : nil })
        if committed { forceUpdate() }
    }

    @discardableResult
    func bindLazyRowResources(to target: Element? = nil, prepare: @escaping (LoomLazyRowLifetime, Value) -> Void,
                              retire: @escaping (LoomLazyRowLifetime) -> Void) -> Bool {
        guard !isRetiringRuntime, trust == .app, let list = target ?? (pageLists.count == 1 ? pageLists.first : nil),
              runtime.bindLazyRowResources(to: list, prepare: prepare, retire: retire) else { return false }
        didBindLazyRowResources()
        return true
    }

    func secretField(_ name: String) -> LoomSecretField {
        if let field = secretFields[name] { return field }
        let field = LoomSecretField()
        bindSecretField(name, field)
        return field
    }

    func element(withId id: String) -> Element? {
        element(id: id)
    }

    func textInputResponder(id: String) -> LoomPlatformResponder? {
        guard !skipsTextInputLookup else { return nil }
        flushForTextInputLookup()
        guard let element = element(id: id) else { return nil }
        if let responder = directTextInputResponder(for: element) { return responder }
        return LoomInputLookup.input(at: element).flatMap(fallbackTextInputResponder)
    }

    func firstTextInputResponder() -> LoomPlatformResponder? {
        guard !skipsTextInputLookup, hasTextInput else { return nil }
        #if os(macOS) && !LOOM_PORTABLE
        if focused == nil, let first = rustPage?.firstInput() { return fallbackTextInputResponder(for: first) }
        #endif
        let next = LoomFocusTraversal.fields(after: focused, in: runtime).lazy.compactMap(fallbackTextInputResponder).first
        return next ?? LoomInputLookup.first(in: runtime.root, open: fallbackTextInputResponder)
    }

    func setInteractionHidden(_ hidden: Bool, id: String) {
        if hidden { holdInteraction(true, id: id) } else { releaseInteraction(id: id) }
    }

    func interactionView(id: String) -> LoomPlatformView? {
        interactionView(id: id, capturesSnapshot: true)
    }

    @discardableResult
    func releaseNative(id: String) -> LoomPlatformView? { pageElement(id: id).flatMap(releaseNative(for:)) }

    @discardableResult
    func releaseNativeControl(id: String) -> LoomNativeControl? { pageElement(id: id).flatMap(releaseNativeControl(for:)) }

    func renderedImage(ofElement id: String, scale: CGFloat) -> (image: LoomPixelImage, frame: CGRect)? {
        prepareRenderedImage()
        guard let frame = pageRect(id: id) else { return nil }
        return renderedImage(of: frame, scale: scale).map { ($0, frame) }
    }

    func overscroll(of element: Element) -> CGFloat {
        element.overscrollY
    }

    func scroll(_ element: Element, by dy: CGFloat) {
        scrollByUser(element, by: dy)
    }

    func setGradientSpace(_ name: String, offset: CGFloat, color: @escaping (CGFloat) -> LoomColor) {
        gradientSpaceStore.set(name, offset: offset, color: color)
        gradientSpaceDidChange(name)
    }

    func setGradientSpaceOffset(_ name: String, _ offset: CGFloat) {
        if gradientSpaceStore.move(name, offset: offset) { gradientSpaceDidChange(name) }
    }

    func removeGradientSpace(_ name: String) {
        if gradientSpaceStore.remove(name) { gradientSpaceDidChange(name) }
    }

    func autoscroll(_ element: Element, with event: LoomInputEvent) { autoscroll(element, with: event, atMost: .infinity) }

    private func autoscroll(_ element: Element, with event: LoomInputEvent, atMost step: CGFloat) {
        LoomDragScroll.timer = nil
        let visible = isRendered(element)
        guard window != nil, visible, loomRustControls || element.maxScrollOffset > 0 else { return }
        let y = convert(event.locationInWindow, from: nil).y, frame = rect(of: element), bars = element.styleScrollerInsets ?? (scrollerInsets.top, scrollerInsets.bottom)
        let top = frame.minY + max(element.contentInsetTop, bars.top), bottom = frame.maxY - max(element.contentInsetBottom, bars.bottom)
        let past = loomRustControls ? CGFloat(loom_wheel_autoscroll(visible, element.maxScrollOffset, y, top, bottom - top)) : y < top ? y - top : max(0, y - bottom)
        guard past != 0 else { return }
        let before = loomRustControls ? element.scrollPosition : element.scrollOffset.y
        scrollByUser(element, by: min(step, max(-step, past)))
        if (loomRustControls ? element.scrollPosition : element.scrollOffset.y) != before { didAutoscroll(element) }
        LoomDragScroll.keep { [weak self, weak element] in element.map { self?.autoscroll($0, with: event, atMost: 24) } }
    }

    @discardableResult
    func scroll(id: String, toOffset y: CGFloat, animated: Bool, duration: Double = 0.35, timing: LoomTiming? = nil, completion: ((Bool) -> Void)? = nil) -> Bool {
        prepareScrollLookup()
        guard let scroll = scrollElement(id: id) else { return false }
        self.scroll(scroll, toOffset: y, animated: animated, duration: duration, timing: timing, completion: completion)
        return true
    }
}

extension LoomView {
    static let focusedFieldSlot = FocusPlan.focusedFieldSlot
    @_spi(LoomTools) public static var appIsActive: () -> Bool = { LoomView.input.isActive }

    package var hearsPointer: Bool { tracksPointerInActiveApp ? Self.appIsActive() : window?.isKeyWindow != false }

    package func isInteractive(_ element: Element) -> Bool {
        element.isInteractive(nativeKinds: nativeKinds)
    }

    func nativeChanged(_ element: Element, _ value: Value) {
        let apply = { LoomNativeControlChange.apply(value, to: element, in: self.runtime) { self.tapPointArguments($0, nil) } }
        if LoomNativeControlChange.flushes(element) {
            flushingNativeChange(apply)
        } else {
            apply()
        }
    }

    func publishFocusedField() {
        FocusPlan.publish(focusedInputElement, after: publishedFocusedField, in: runtime) { publishedFocusedField = $0 }
    }

    func footerInsetDidChange(from oldValue: CGFloat) {
        if footerInset != oldValue, committed, applyScrollInsets(reset: oldValue > 0) { forceUpdate() }
    }

    func resumeRetiredRowUpdate() {
        rowRetirement.resume { update(context: $0.context, document: $0.document, bindLazyRowResources: $0.binder) }
    }

    private func invalidateMediaSizes(_ names: [Value]) {
        var reply = names.isEmpty ? nil : (runtime.pageSession ?? layoutEngine.hostedSession)?.request([.string("mediaChanged"), .list(names)])
        if reply?.byte() != 1 || reply?.isAtEnd != true { layoutEngine.mediaGeneration &+= 1 }
    }

    func childDocumentsChanged(from old: [String: LoomChildDocument]) {
        syncChildDocumentHooks()
        let changes = LoomChildDocumentChanges.compare(old, childDocuments)
        guard !changes.isEmpty else { return }
        invalidateMediaSizes(changes.keys.map(Value.string))
        pendingChildViews = .init()
        for element in childSlots where changes[element.style.image] != nil { replaceChildDocument(for: element) }
        if committed { redrawAll() }
    }

    func observeVisibleRect() {
        guard visibleRects.restart(attached: window != nil, hasCallback: observesVisibleRect) else { return }
        let report: () -> Void = { [weak self] in self?.reportVisibleRect() }
        for view in sequence(first: self as LoomPlatformView, next: \.superview) {
            visibleRects.observers.append(NotificationCenter.default.observe(LoomPlatformView.frameDidChangeNotification, of: view, report))
            observeVisibleRectAncestor(view, report: report)
        }
        reportVisibleRect()
    }

    func reportVisibleRect() {
        guard window != nil, observesVisibleRect else { return }
        let rect = visibleRect
        guard visibleRects.update(rect) else { return }
        onVisibleRectChange?(rect)
        visibleRectDidChange()
    }

    var interactionRoot: Element { runtime.root }
    var interactionBounds: CGRect { bounds }
    func interactionElement(_ id: String) -> Element? { element(id: id) }
    func interactionRadius(_ element: Element) -> CGFloat { element.appKitLayer?.cornerRadius ?? 0 }
    func makeInteractionProxy(_ id: String) -> LoomInteractionView { LoomInteractionView(host: self, elementId: id) }

    func attachInteractionProxy(_ proxy: LoomInteractionView) {
        if proxy.superview !== self { addSubview(proxy, positioned: .below, relativeTo: nil) }
    }
}
