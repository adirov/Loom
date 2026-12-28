import Foundation
import LoomCore

open class LoomSearchFieldBase: LoomSearchEditor {
    public static let defaultEditorOnly = false

    private var spinnerRun = LoomSpinnerRun()
    private var loomEditor: LoomSearchEditorControl?

    public var bareInsets: LoomSearchFieldLayout.BareInsets? {
        didSet {
            guard bareInsets != oldValue, let field else { return }
            if (bareInsets == nil) != (oldValue == nil) { field.applyStyle() } else { field.layoutParts(animated: false) }
        }
    }

    var label = "" {
        didSet {
            guard label != oldValue, let field else { return }
            styleInput(ink: field.style.textColor, title: field.style.placeholder)
        }
    }

    private var field: LoomSearchField? { self as? LoomSearchField }
    var baseBareInsets: LoomSearchFieldLayout.BareInsets? { bareInsets }
    var isBare: Bool { bareInsets != nil }
    var scale: CGFloat { window?.loomRasterScale ?? LoomMenuScreen.main?.scale ?? 2 }
    var spinnerFrame: CGRect { field?.layout.spinnerFrame ?? .zero }
    var searchEditorControl: LoomNativeControl? { loomEditor }
    var searchEditorView: LoomPlatformView? { scroll }
    func clearFrame(scale: CGFloat) -> CGRect { field?.layout.clearFrame(scale: scale) ?? .zero }
    public override var inputFrame: CGRect { field?.layout.inputFrame ?? .zero }

    func configureField() {
        setup = { [unowned self] in
            let style = field!.style
            return Setup(frame: editorOnly ? .zero : hostRect(inputFrame), font: style.font, ink: style.textColor, title: style.placeholder,
                         hidden: !editorOnly && field?.state != .focus)
        }
        bidi = { storage, range in
            TextKitLayout.bidiLine(storage, range: range, full: range).map { line in
                (line.rightToLeftBase, { line.step(from: line.caret($0).primary, right: $1, text: storage.string as NSString)?.index })
            }
        }
        if !editorOnly { field?.applyStyle() }
    }

    func configureSearchPresentation(_ presentation: LoomView) {
        self.presentation = presentation
        presentation.usesAppKitAccessibility = true
        presentation.pointerTrackingRects = []
        clearElement.setAccessibilityParent(presentation)
        _ = makeInput()
        if let scroll = releaseScroll() {
            loomEditor = LoomSearchEditorControl(view: scroll) { [weak self] size in self?.sizeEditor(for: size) }
        }
        presentation.hostAccessibilityChildren = { [weak self, weak presentation] defaults in
            guard let self, let field, let presentation else { return defaults() }
            return field.model.showsText ? field.spokenChildren(defaults) : accessibilityFieldChildren(parent: presentation)
        }
    }

    func searchWindowDidChange(_ change: LoomWindowChange) {}
    func focusSearchInput() { focusInput() }
    func didUpdateLoomChrome() { input?.isHidden = field?.model.showsText != true }

    func applyLoomEditorStyle(_ style: LoomSearchField.Style) {
        styleInput(ink: style.textColor, title: style.placeholder)
    }

    func applyNativeStyle(_ style: LoomSearchField.Style, placeholderImage: CGImage?) {
        layer.backgroundColor = isBare ? nil : style.background
        layer.cornerRadius = isBare ? 0 : style.cornerRadius
        placeholder.contents = isBare ? nil : placeholderImage
        placeholder.contentsScale = scale
        icon.contents = isBare ? nil : style.searchImage
        icon.contentsScale = scale
        clear.contents = isBare ? nil : style.clearImage
        clear.contentsScale = scale
        styleInput(ink: style.textColor, title: style.placeholder)
        spinnerRun.stop()
        loadingDidChange()
        layoutParts(animated: false)
    }

    static func drawPlaceholder(_ line: LoomShapedLine, string: String, font: LoomFont, color: CGColor, raster: LoomSearchPlaceholderRasterPlan, scale: CGFloat) -> CGImage? {
        guard let pixels = raster.pixelSize(scale: scale),
              let ctx = LoomRasterSpace.context(width: pixels.width, height: pixels.height) else { return nil }
        ctx.drawPlaceholder(line, at: raster.textOrigin, height: pixels.height, scale: scale)
        return ctx.makeImage()
    }

    func loadingDidChange() {
        guard let field else { return }
        if editorOnly {
            field.publishLoomChrome(animated: false)
            return
        }
        let model = field.model, loading = model.showsSpinner
        spinner.isHidden = !loading
        clear.isHidden = !model.showsClear
        guard loading else {
            spinner.removeAnimation(forKey: "spin")
            spinner.contents = nil
            spinnerRun.stop()
            return
        }
        let color = field.style.textColor.inSRGB
        let key = LoomSpinnerKey(color: ImageLayer.colorKey(color), width: LoomSearchFieldLayout.spinnerSize.width, height: LoomSearchFieldLayout.spinnerSize.height, scale: scale)
        guard spinnerRun.restarts(key, isRunning: spinner.animation(forKey: "spin") != nil) else { return }
        spinner.contentsScale = scale
        guard let frames = SpinnerLayer.frames(key, color: color) else { return }
        spinner.spin(frames)
    }

    func layoutDidChange(animated: Bool) { layoutParts(animated: animated) }

    func layoutParts(animated: Bool) {
        guard let field else { return }
        if editorOnly {
            field.publishLoomChrome(animated: animated)
            return
        }
        if layer.bounds.size != frame.size { layer.bounds = bounds }
        let layout = field.layout, h = layout.holderFrame
        icon.frame = layout.iconFrame
        placeholder.frame = layout.placeholderFrame
        let moves = holder.frame.minX != h.minX
        let slides = animated && moves
        let previousX = slides ? (holder.presentation()?.frame.minX ?? holder.frame.minX) : h.minX
        holder.frame = h
        clear.frame = layout.clearFrame(scale: scale)
        spinner.frame = layout.spinnerFrame
        placeParts()
        if slides {
            slideHolder(by: previousX - h.minX, editor: field.state == .focus)
        } else if moves {
            holder.removeAnimation(forKey: "search.slide")
        }
        if moves && (!animated || field.state == .none) {
            input?.layer?.removeAnimation(forKey: "search.slide")
        }
    }

    func enterFocusState() {
        let input = makeInput()
        if scroll?.isHidden == true { scroll?.isHidden = false }
        input.isHidden = false
        if field?.becoming != true { focusInput() }
    }

    func leaveFocusState() {
        resignInput()
        if !editorOnly { scroll?.isHidden = true }
        if let input, !input.string.isEmpty { input.string = "" }
    }

    func didTransitionState(focused: Bool, animated: Bool) {
        guard !editorOnly else { return }
        if focused {
            clear.isHidden = false
            clear.opacity = 1
            if animated { fadeClear(from: 0, to: 1) }
        } else {
            placeholder.isHidden = false
            clear.isHidden = true
            if animated { fadeClear(from: 1, to: 0) }
            clear.opacity = 0
        }
    }

    func applyEditorString(_ string: String) {
        if string.isEmpty, input == nil { return }
        fillInput(string)
    }

    func resizeHost(to size: CGSize, animated: Bool) {
        guard animated, size != frame.size else {
            frame.size = size
            return
        }
        animateResize { frame.size = size }
    }

    private func showTypedText() {
        guard let field, input != nil else { return }
        switch LoomSearchChromeState.typedText(field.model, editorOnly: editorOnly, changing: field.loomStateChanging) {
        case let .editor(publish):
            layoutInput()
            if publish { field.publishLoomChrome(animated: false) }
        case let .focused(hidden):
            if placeholder.isHidden != hidden { placeholder.isHidden = hidden }
            layoutInput()
        case let .unfocused(hidden, shown):
            if placeholder.isHidden != hidden { placeholder.isHidden = hidden }
            if scroll?.isHidden != !shown { scroll?.isHidden = !shown }
            clear.opacity = shown ? 1 : 0
            loadingDidChange()
            layoutParts(animated: false)
        }
    }

    public override func frameChanged(from old: CGRect) {
        if frame.size != old.size { layoutParts(animated: false) } else { placeParts() }
    }

    public override func backingPropertiesChanged() { field?.applyStyle() }
    public override func editorFocused(_ focused: Bool) { field?.performResponderChange(focused) }

    public override func editorAccepts(_ string: String?, in range: NSRange, isEmpty: Bool) -> Bool {
        field?.validateReplacement(string, in: range, isEmpty: isEmpty) ?? false
    }

    public override func editorChanged() {
        guard let field, let input else { return }
        if !input.hasMarkedText(), let storage = input.textStorage {
            LoomWritingDirection.alignParagraphs(storage, around: NSRange(location: 0, length: storage.length))
        }
        let trimmed = LoomSearchChromeState.trimmed(input.string)
        if trimmed != input.string {
            field.setString(trimmed)
            return
        }
        field.onText?(LoomSearchFieldText.query(trimmed))
        field.reportSnapshot()
        showTypedText()
    }

    public override func editorMoved() { showTypedText() }

    public override func editorHandles(_ command: Selector) -> Bool {
        guard let onEditCommand = field?.onEditCommand, let command = LoomFieldCommand(NSStringFromSelector(command)) else { return false }
        return onEditCommand(command)
    }

    public override func editorCancelled() {
        field?.setString("")
        field?.focus()
    }

    public override func editorEditing(_ began: Bool) { field?.answerEditor(began ? .editingBegan : .editingEnded) }
    public override func editorLeaves(for newWindow: LoomHostWindow?) { field?.handleWindowDeparture(to: newWindow) }

    public override func mouseDown(at p: CGPoint) {
        guard let field, isEnabled, !editorOnly else { return }
        pressedClear = field.model.pressesClear(at: p, in: field.layout, scale: scale)
    }

    public override func mouseUp(at p: CGPoint) {
        guard let field, let pressedClear else { return }
        self.pressedClear = nil
        switch field.model.release(at: p, pressedClear: pressedClear, isResponder: field.isResponder, in: field.layout, scale: scale) {
        case .ignore: break
        case .cancel: requestCancel()
        case .focus: field.change(state: .focus, animated: true)
        case .refocus: focusInput()
        }
    }

    public override var accessibilityShowsField: Bool {
        guard let field else { return false }
        return editorOnly ? !field.model.showsText : scroll?.isHidden != false
    }

    public override func accessibilityPress() -> Bool {
        guard isEnabled else { return false }
        field?.answerEditor(.accessibility)
        return true
    }

    public override func accessibilityFocusChanged(_ focused: Bool) {
        if focused, accessibilityShowsField { _ = accessibilityPress() }
    }

    public override func accessibilitySetValue(_ value: Any?) {
        guard isEnabled else { return }
        if accessibilityShowsField { _ = accessibilityPress() }
        makeInput().setAccessibilityValue((value as? NSAttributedString)?.string ?? (value as? String) ?? "")
    }

    public override var showsClearForAccessibility: Bool {
        guard let field else { return false }
        return isEnabled && !editorOnly && clearAccessibilityLabel != nil && (!clear.isHidden || field.model.showsSpinner)
    }

    public override var accessibleTitle: String {
        label.isEmpty ? (field?.style.placeholder ?? "") : label
    }

    public override var clearScreenFrame: CGRect {
        guard let field, window != nil else { return .zero }
        if editorOnly {
            guard let presentation = field.loomPresentation, let frame = field.loomClearFrame else { return .zero }
            return presentation.screenRect(frame)
        }
        return host?.screenRect(hostRect(field.model.showsSpinner ? spinner.frame : clear.frame)) ?? .zero
    }

    public override var screenFrame: CGRect {
        guard window != nil else { return .zero }
        if let presentation = field?.loomPresentation { return presentation.screenRect(presentation.bounds) }
        return host?.screenRect(hostRect(bounds)) ?? .zero
    }
}

extension LoomView {
    func searchField(at p: CGPoint) -> LoomSearchField? {
        guard searchFieldControls > 0, let e = rustDeferredLayout ? rustPage?.field(.searchField, at: p) : uncoveredControl(.searchField, at: p) else { return nil }
        return (natives[ObjectIdentifier(e)] as? LoomSearchFieldControl)?.search
    }

    public func searchField(for e: Element) -> LoomSearchField? {
        (natives[ObjectIdentifier(e)] as? LoomSearchFieldControl)?.search
    }

    func searchFieldPoint(_ field: LoomSearchField, _ p: CGPoint) -> CGPoint {
        let host = field.host.map { convert(p, to: $0) } ?? p
        return CGPoint(x: host.x - field.frame.minX, y: host.y - field.frame.minY)
    }

    func searchFieldMouseDown(_ p: CGPoint) -> Bool {
        guard let field = searchField(at: p) else { return false }
        searchFieldTracking = field
        field.mouseDown(at: searchFieldPoint(field, p))
        return true
    }

    func searchFieldMouseUp(_ p: CGPoint) -> Bool {
        guard let field = searchFieldTracking else { return false }
        searchFieldTracking = nil
        field.mouseUp(at: searchFieldPoint(field, p))
        return true
    }
}

private final class LoomSearchEditorControl: LoomNativeMotionControl, LoomHostProvider {
    let nativeHost: LoomHost
    private let resize: (CGSize) -> Void

    init(view: LoomHost, resize: @escaping (CGSize) -> Void) {
        nativeHost = view
        self.resize = resize
    }

    func update(_ element: Element, theme: LoomTheme, animated: Bool) {
        resize(element.frame.size)
    }

    func move(to frame: CGRect, curve: LoomCurve?) {
        nativeHost.slideDocument(to: frame, curve: curve)
    }
}
