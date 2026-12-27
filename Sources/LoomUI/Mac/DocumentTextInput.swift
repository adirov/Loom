import AppKit
import LoomCore

public protocol LoomDocumentTextInput: LoomDocumentTextInputBase {
    var markedAttributes: [NSAttributedString.Key] { get }
    var undoManager: UndoManager? { get }
    func substring(in proposedRange: NSRange) -> (text: NSAttributedString, range: NSRange)?
    func accessibilityRange(at point: NSPoint) -> NSRange
    func allowsCommand(_ action: Selector) -> Bool?
    func validateItem(_ item: NSValidatedUserInterfaceItem) -> Bool?
    var draggedTypes: [NSPasteboard.PasteboardType] { get }
    func dragOperation(_ info: NSDraggingInfo, at point: NSPoint) -> NSDragOperation?
    func performDrop(_ info: NSDraggingInfo, at point: NSPoint) -> Bool?
    func endDrag()
    func acceptsService(sendType: NSPasteboard.PasteboardType?, returnType: NSPasteboard.PasteboardType?) -> Bool
    func writeSelection(to pasteboard: NSPasteboard, types: [NSPasteboard.PasteboardType]) -> Bool
    func readSelection(from pasteboard: NSPasteboard) -> Bool
    func performCommand(_ action: Selector, sender: Any?) -> Bool
    func menu(for event: NSEvent) -> NSMenu?
    func acceptsFirstMouse(_ event: NSEvent?) -> Bool?
}

public extension LoomDocumentTextInput {
    var markedAttributes: [NSAttributedString.Key] { [] }
    func validateItem(_ item: NSValidatedUserInterfaceItem) -> Bool? { nil }
    var draggedTypes: [NSPasteboard.PasteboardType] { [] }
    func dragOperation(_ info: NSDraggingInfo, at point: NSPoint) -> NSDragOperation? { nil }
    func performDrop(_ info: NSDraggingInfo, at point: NSPoint) -> Bool? { nil }
    func endDrag() {}
    func acceptsService(sendType: NSPasteboard.PasteboardType?, returnType: NSPasteboard.PasteboardType?) -> Bool { false }
    func writeSelection(to pasteboard: NSPasteboard, types: [NSPasteboard.PasteboardType]) -> Bool { false }
    func readSelection(from pasteboard: NSPasteboard) -> Bool { false }
    func menu(for event: NSEvent) -> NSMenu? { nil }
    func acceptsFirstMouse(_ event: NSEvent?) -> Bool? { nil }
}

extension LoomView: NSServicesMenuRequestor {
    public override func validRequestor(forSendType sendType: NSPasteboard.PasteboardType?, returnType: NSPasteboard.PasteboardType?) -> Any? {
        if let documentTextInput, documentTextInput.acceptsService(sendType: sendType, returnType: returnType) { return self }
        return super.validRequestor(forSendType: sendType, returnType: returnType)
    }

    public func writeSelection(to pboard: NSPasteboard, types: [NSPasteboard.PasteboardType]) -> Bool {
        documentTextInput?.writeSelection(to: pboard, types: types) ?? false
    }

    public func readSelection(from pboard: NSPasteboard) -> Bool {
        documentTextInput?.readSelection(from: pboard) ?? false
    }
}

extension LoomView: NSTextInputClient, NSUserInterfaceValidations {
    public override var inputContext: NSTextInputContext? {
        guard documentTextInput != nil else { return nil }
        if let documentInputContext { return documentInputContext }
        let context = NSTextInputContext(client: self)
        documentInputContext = context
        return context
    }

    public override var canBecomeKeyView: Bool {
        documentTextInput == nil ? super.canBecomeKeyView : acceptsFirstResponder
    }

    public override var undoManager: UndoManager? {
        documentTextInput?.undoManager ?? super.undoManager
    }

    public override func menu(for event: NSEvent) -> NSMenu? {
        documentTextInput?.menu(for: event) ?? super.menu(for: event)
    }

    public func insertText(_ string: Any, replacementRange: NSRange) {
        guard let text = Self.inputText(string) else { return }
        documentTextInput?.insert(text, replacing: replacementRange)
    }

    public func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        guard let text = Self.inputText(string) else { return }
        documentTextInput?.mark(text, selecting: selectedRange, replacing: replacementRange)
    }

    private static func inputText(_ raw: Any) -> String? {
        (raw as? String) ?? (raw as? NSAttributedString)?.string
    }

    public func unmarkText() { documentTextInput?.unmark() }
    public func hasMarkedText() -> Bool { markedRange().location != NSNotFound }
    public func markedRange() -> NSRange { documentTextInput?.markedRange ?? NSRange(location: NSNotFound, length: 0) }
    public func selectedRange() -> NSRange { documentTextInput?.selection ?? NSRange(location: NSNotFound, length: 0) }
    public func validAttributesForMarkedText() -> [NSAttributedString.Key] { documentTextInput?.markedAttributes ?? [] }

    public func attributedSubstring(forProposedRange range: NSRange, actualRange: NSRangePointer?) -> NSAttributedString? {
        guard let result = documentTextInput?.substring(in: range) else { return nil }
        actualRange?.pointee = result.range
        return result.text
    }

    public func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
        guard let result = documentTextInput?.rect(for: range) else { return .zero }
        actualRange?.pointee = result.range
        return editorScreenRect(result.rect)
    }

    public func characterIndex(for screenPoint: NSPoint) -> Int {
        guard let documentTextInput else { return NSNotFound }
        guard let window else { return documentTextInput.selection.location }
        return documentTextInput.index(at: convert(window.convertPoint(fromScreen: screenPoint), from: nil))
    }

    public override func doCommand(by selector: Selector) {
        if documentTextInput?.performCommand(selector, sender: nil) == true { return }
        super.doCommand(by: selector)
    }

    public override func tryToPerform(_ action: Selector, with object: Any?) -> Bool {
        if documentTextInput?.performCommand(action, sender: object) == true { return true }
        return super.tryToPerform(action, with: object)
    }

    public func validateUserInterfaceItem(_ item: NSValidatedUserInterfaceItem) -> Bool {
        guard let action = item.action else { return false }
        guard let documentTextInput else { return true }
        return LoomDocumentTextInputPolicy.validationResult(documentTextInput.validateItem(item), allows: documentTextInput.allowsCommand(action))
    }

    @objc public func cut(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(cut(_:)), sender: sender) }
    @objc public func paste(_ sender: Any?) { _ = documentTextInput?.performCommand(NSSelectorFromString("paste:"), sender: sender) }
    @objc public func undo(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(undo(_:)), sender: sender) }
    @objc public func redo(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(redo(_:)), sender: sender) }

    static let documentTextInputActions = Set(LoomDocumentTextInputPolicy.requiredActionNames.map(NSSelectorFromString))

    static let documentTextInputOptionalActions = Set(LoomDocumentTextInputPolicy.optionalActionNames.map(NSSelectorFromString))

    @objc(delete:) public func deleteSelection(_ sender: Any?) { _ = documentTextInput?.performCommand(NSSelectorFromString("delete:"), sender: sender) }
    @objc public func pasteAsPlainText(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(pasteAsPlainText(_:)), sender: sender) }
    @objc public func toggleContinuousSpellChecking(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(toggleContinuousSpellChecking(_:)), sender: sender) }
    @objc public func toggleGrammarChecking(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(toggleGrammarChecking(_:)), sender: sender) }
    @objc public func toggleAutomaticSpellingCorrection(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(toggleAutomaticSpellingCorrection(_:)), sender: sender) }
    @objc public func toggleAutomaticQuoteSubstitution(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(toggleAutomaticQuoteSubstitution(_:)), sender: sender) }
    @objc public func toggleAutomaticDashSubstitution(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(toggleAutomaticDashSubstitution(_:)), sender: sender) }
    @objc public func toggleAutomaticTextReplacement(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(toggleAutomaticTextReplacement(_:)), sender: sender) }
    @objc public func checkSpelling(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(checkSpelling(_:)), sender: sender) }
    @objc public func showGuessPanel(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(showGuessPanel(_:)), sender: sender) }
    @objc public func ignoreSpelling(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(ignoreSpelling(_:)), sender: sender) }
    @objc public func changeSpelling(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(changeSpelling(_:)), sender: sender) }
    @objc public func toggleSmartInsertDelete(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(toggleSmartInsertDelete(_:)), sender: sender) }
    @objc public func toggleAutomaticLinkDetection(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(toggleAutomaticLinkDetection(_:)), sender: sender) }
    @objc public func toggleAutomaticDataDetection(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(toggleAutomaticDataDetection(_:)), sender: sender) }
    @objc public func replaceQuotesInSelection(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(replaceQuotesInSelection(_:)), sender: sender) }
    @objc public func replaceDashesInSelection(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(replaceDashesInSelection(_:)), sender: sender) }
    @objc public func replaceTextInSelection(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(replaceTextInSelection(_:)), sender: sender) }
    @objc public func orderFrontSubstitutionsPanel(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(orderFrontSubstitutionsPanel(_:)), sender: sender) }
    @objc public func startSpeaking(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(startSpeaking(_:)), sender: sender) }
    @objc public func stopSpeaking(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(stopSpeaking(_:)), sender: sender) }
    public override func uppercaseWord(_ sender: Any?) {
        if documentTextInput?.performCommand(#selector(uppercaseWord(_:)), sender: sender) == true { return }
        passToNextResponder(#selector(uppercaseWord(_:)), sender: sender)
    }
    public override func lowercaseWord(_ sender: Any?) {
        if documentTextInput?.performCommand(#selector(lowercaseWord(_:)), sender: sender) == true { return }
        passToNextResponder(#selector(lowercaseWord(_:)), sender: sender)
    }
    public override func capitalizeWord(_ sender: Any?) {
        if documentTextInput?.performCommand(#selector(capitalizeWord(_:)), sender: sender) == true { return }
        passToNextResponder(#selector(capitalizeWord(_:)), sender: sender)
    }

    @objc public func toggleBoldface(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(toggleBoldface(_:)), sender: sender) }
    @objc public func toggleItalics(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(toggleItalics(_:)), sender: sender) }
    @objc public func toggleUnderline(_ sender: Any?) { _ = documentTextInput?.performCommand(#selector(toggleUnderline(_:)), sender: sender) }

    private func passToNextResponder(_ action: Selector, sender: Any?) {
        _ = nextResponder?.tryToPerform(action, with: sender)
    }

    public override func selectAll(_ sender: Any?) {
        prepareInput()
        if documentTextInput?.performCommand(#selector(selectAll(_:)), sender: sender) == true { return }
        passToNextResponder(#selector(selectAll(_:)), sender: sender)
    }

    public override func accessibilityIsIgnored() -> Bool {
        documentTextInput == nil ? super.accessibilityIsIgnored() : false
    }

    public override func accessibilityLabel() -> String? {
        documentTextInput?.accessibility.label ?? super.accessibilityLabel()
    }

    public override func setAccessibilityLabel(_ label: String?) {
        guard let documentTextInput else { super.setAccessibilityLabel(label); return }
        documentTextInput.setAccessibilityLabel(label)
    }

    public override func accessibilityPlaceholderValue() -> String? {
        documentTextInput?.accessibility.placeholder ?? super.accessibilityPlaceholderValue()
    }

    public override func accessibilityValue() -> Any? {
        documentTextInput?.accessibility.value ?? super.accessibilityValue()
    }

    public override func isAccessibilityFocused() -> Bool {
        documentTextInput == nil ? super.isAccessibilityFocused() : window?.firstResponder === self
    }

    public override func setAccessibilityFocused(_ focused: Bool) {
        guard documentTextInput != nil else { super.setAccessibilityFocused(focused); return }
        if focused { window?.makeFirstResponder(self) }
    }

    public override func accessibilityNumberOfCharacters() -> Int {
        documentTextInput?.accessibility.characterCount ?? super.accessibilityNumberOfCharacters()
    }

    public override func accessibilitySelectedTextRange() -> NSRange {
        documentTextInput?.accessibility.selection ?? super.accessibilitySelectedTextRange()
    }

    public override func setAccessibilitySelectedTextRange(_ range: NSRange) {
        guard let documentTextInput else { super.setAccessibilitySelectedTextRange(range); return }
        documentTextInput.accessibilitySelect(range)
    }

    public override func accessibilitySelectedText() -> String? {
        documentTextInput?.accessibility.selectedText ?? super.accessibilitySelectedText()
    }

    public override func accessibilityVisibleCharacterRange() -> NSRange {
        documentTextInput?.accessibility.visibleCharacterRange ?? super.accessibilityVisibleCharacterRange()
    }

    public override func accessibilityInsertionPointLineNumber() -> Int {
        guard let documentTextInput else { return super.accessibilityInsertionPointLineNumber() }
        return accessibilityLine(for: documentTextInput.accessibility.selection.location)
    }

    public override func accessibilityLine(for index: Int) -> Int {
        guard let documentTextInput else { return super.accessibilityLine(for: index) }
        return documentTextInput.accessibility.line(for: index)
    }

    public override func accessibilityRange(forLine line: Int) -> NSRange {
        guard let documentTextInput else { return super.accessibilityRange(forLine: line) }
        return documentTextInput.accessibility.range(forLine: line)
    }

    public override func accessibilityString(for range: NSRange) -> String? {
        guard let documentTextInput else { return super.accessibilityString(for: range) }
        return documentTextInput.accessibility.string(for: range)
    }

    public override func accessibilityAttributedString(for range: NSRange) -> NSAttributedString? {
        guard documentTextInput != nil else { return super.accessibilityAttributedString(for: range) }
        return accessibilityString(for: range).map { NSAttributedString(string: $0) }
    }

    public override func accessibilityRange(for index: Int) -> NSRange {
        guard let documentTextInput else { return super.accessibilityRange(for: index) }
        return documentTextInput.accessibility.characterRange(at: index)
    }

    public override func accessibilityRange(for point: NSPoint) -> NSRange {
        guard let documentTextInput else { return super.accessibilityRange(for: point) }
        guard let window else { return NSRange(location: NSNotFound, length: 0) }
        return documentTextInput.accessibilityRange(at: convert(window.convertPoint(fromScreen: point), from: nil))
    }

    public override func accessibilityFrame(for range: NSRange) -> NSRect {
        guard let documentTextInput else { return super.accessibilityFrame(for: range) }
        guard window != nil else { return .zero }
        return editorScreenRect(documentTextInput.accessibilityRect(for: range))
    }

    private func editorScreenRect(_ rect: NSRect) -> NSRect {
        guard let window else { return rect }
        return window.convertToScreen(convert(rect, to: nil))
    }
}

extension LoomView {
    func observeFocusedField(_ window: NSWindow?) {
        focusedFieldObservation = nil
        guard LoomDocumentEventBindingPolicy.shouldObserveFocusedField(
            hasWindow: window != nil,
            hasFocusedFieldSlot: runtime.document.slot(named: LoomView.focusedFieldSlot) != nil
        ), let window else { return }
        focusedFieldObservation = window.observe(\.firstResponder, options: []) { [weak self] _, _ in
            if Thread.isMainThread { self?.publishFocusedField() } else { DispatchQueue.main.async { self?.publishFocusedField() } }
        }
        publishFocusedField()
    }

    var respondingInputElement: Element? {
        guard let first = window?.firstResponder else { return nil }
        if let e = focusedKeyField?.owner { return e }
        let firstView = first as? NSView
        for (id, n) in natives {
            guard let input = n as? LoomNativeTextInput, let e = renderer.controls[id], e.kind == .textField || e.kind.isFieldInput else { continue }
            if input.responder === first || firstView?.isDescendant(of: input.view) == true { return e }
        }
        for (id, field) in fields where field === first || field.currentEditor() === first {
            if let e = renderer.controls[id] { return e }
        }
        return nil
    }
}

extension LoomView: DocumentEventHost {
    public var documentEventTime: Double { CACurrentMediaTime() }

    func removeWindowInputMonitor() {
        if let monitor = windowInputMonitor { NSEvent.removeMonitor(monitor) }
        windowInputMonitor = nil
    }

    func updateWindowInputMonitor() {
        let needed = LoomDocumentEventBindingPolicy.needsWindowInputMonitor(
            hasWindow: window != nil, isAppTrust: runtime.trust == .app,
            hasHandler: runtime.hasHandler(Self.windowInputHandler)
        )
        switch LoomDocumentEventBindingPolicy.monitorTransition(needed: needed, installed: windowInputMonitor != nil) {
        case .keep: return
        case .remove: removeWindowInputMonitor()
        case .install:
            windowInputMonitor = NSEvent.addLocalMonitorForEvents(matching: [.scrollWheel, .leftMouseDown, .rightMouseDown]) { [weak self] event in
                guard let self, let window = self.window, event.window === window, self.runtime.trust == .app else { return event }
                self.reportWindowInput(event, in: window)
                return event
            }
        }
    }

    func reportWindowInput(_ event: NSEvent, in window: NSWindow) {
        let input: DocumentWindowInput
        switch event.type {
        case .scrollWheel:
            input = LoomDocumentEventBindingPolicy.windowInput(
                eventKind: .scroll, dx: Double(event.scrollingDeltaX), dy: Double(event.scrollingDeltaY),
                phase: LoomEventPhase(event.phase), precise: event.hasPreciseScrollingDeltas,
                momentum: !event.momentumPhase.isEmpty
            )
        case .leftMouseDown:
            input = LoomDocumentEventBindingPolicy.windowInput(eventKind: .primaryDown, control: event.modifierFlags.contains(.control))
        default:
            input = LoomDocumentEventBindingPolicy.windowInput(eventKind: .secondaryDown)
        }
        reportWindowInput(input, over: windowInputIsOver(event, in: window))
    }

    private func windowInputIsOver(_ event: NSEvent, in window: NSWindow) -> Bool {
        guard bounds.contains(convert(event.locationInWindow, from: nil)), let content = window.contentView,
              let hit = content.hitTest(content.convert(event.locationInWindow, from: nil)) else { return false }
        return hit.isDescendant(of: self)
    }
}

extension LoomView: LoomGestureHost {
    public var pointerGestureActive: Bool { gestures.isActive }
    package var heldModifiers: LoomModifierFlags { LoomView.input.modifiers }
    package var isInWindow: Bool { window != nil }
    package var tracksPointer: Bool {
        get { renderer.tracking }
        set { renderer.tracking = newValue }
    }

    public func beginDragGesture(at p: CGPoint) {
        gestureMouseDown(p)
    }

    package func dragDidEnd() {
        if LoomDocumentEventBindingPolicy.shouldSettleOffscreenRows(isLiveResizing: isLiveResizing) { settleOffscreenRows() }
    }

    package func monitorPinches(_ handle: @escaping (LoomPinchEvent) -> Bool) -> LoomEventMonitor? {
        LoomView.input.monitor([.magnify, .rotate]) { [weak self] event in
            guard let self, let window = self.window, event.eventWindow === window else { return false }
            let kind = LoomDocumentEventBindingPolicy.gestureKind(for: event.eventKind)
            return handle(LoomPinchEvent(kind: kind == .magnify ? .magnify : .rotate, location: self.convert(event.locationInWindow, from: nil),
                                         phase: event.eventPhase, amount: LoomDocumentEventBindingPolicy.gestureAmount(
                                            for: kind, magnification: event.magnification, rotation: event.rotation)))
        }
    }

    func gestureMagnify(_ event: LoomInputEvent, at p: CGPoint) -> Bool {
        gestureMagnify(at: p, phase: event.eventPhase, magnification: event.magnification)
    }

    func gestureRotate(_ event: LoomInputEvent, at p: CGPoint) -> Bool {
        gestureRotate(at: p, phase: event.eventPhase, degrees: CGFloat(event.rotation))
    }

    func gestureScroll(_ event: LoomInputEvent, at p: CGPoint) -> Bool {
        gestureScroll(at: p, phase: event.eventPhase, momentum: event.eventMomentum, dx: event.scrollingDeltaX, dy: event.scrollingDeltaY,
                      timestamp: event.timestamp, precise: event.hasPreciseScrollingDeltas, modifiers: event.eventModifiers, inverted: event.isDirectionInvertedFromDevice)
    }
}

public extension LoomView {
    func routeCapturedPointer(_ event: NSEvent) -> Bool { routeCapturedPointer(event as LoomInputEvent) }
    func capturesGesture(_ event: NSEvent) -> Bool { capturesGesture(event as LoomInputEvent) }
    func deliverCapturedGesture(_ event: NSEvent) { deliverCapturedGesture(event as LoomInputEvent) }
}

@MainActor
final class LoomAllowFilter {
    private var rule = LoomAllowRule()
    private var restoring = false

    var pattern: String {
        get { rule.pattern }
        set { rule.pattern = newValue }
    }

    func willChange(_ textView: NSTextView, _ affectedCharRange: NSRange, _ replacementString: String?) {
        guard !restoring, replacementString != nil, !pattern.isEmpty else { return }
        rule.willChange(textView.string, in: affectedCharRange, marked: textView.hasMarkedText() ? textView.markedRange() : nil)
    }

    func didChange(_ notification: Notification) -> Bool {
        guard !restoring else { return false }
        guard let editor = notification.object as? NSTextView else { return true }
        switch rule.didChange(editor.string, isComposing: editor.hasMarkedText()) {
        case .keep: return true
        case .wait: return false
        case let .rewrite(text, inserted):
            restoring = true
            defer { restoring = false }
            editor.insertText(text, replacementRange: inserted)
            return true
        case let .restore(text, inserted, selection):
            restoring = true
            defer { restoring = false }
            editor.insertText(text, replacementRange: inserted)
            editor.setSelectedRange(selection)
            return false
        }
    }

    func shouldChange(_ field: NSTextField, _ textView: NSTextView, _ range: NSRange, _ replacement: String?) -> Bool {
        if field.cell?.usesSingleLineMode == true, let line = replacement.flatMap(LoomSingleLine.joined) {
            if !line.isEmpty { textView.insertText(line, replacementRange: range) }
            return false
        }
        willChange(textView, range, replacement)
        return true
    }

    func finishComposition(_ editor: NSText) -> Bool {
        guard let editor = editor as? NSTextView else { return false }
        if editor.hasMarkedText() {
            willChange(editor, editor.markedRange(), "")
            guard rule.isPending else { return false }
            editor.unmarkText()
            editor.inputContext?.discardMarkedText()
        }
        return rule.isPending && didChange(Notification(name: NSText.didChangeNotification, object: editor))
    }
}

final class LoomTextInputField: NSTextField, NSTextViewDelegate {
    let filter = LoomAllowFilter()

    func textView(_ textView: NSTextView, shouldChangeTextIn affectedCharRange: NSRange, replacementString: String?) -> Bool {
        filter.shouldChange(self, textView, affectedCharRange, replacementString)
    }

    override func textDidChange(_ notification: Notification) {
        if filter.didChange(notification) { super.textDidChange(notification) }
    }

    override func textShouldEndEditing(_ textObject: NSText) -> Bool {
        if filter.finishComposition(textObject) {
            super.textDidChange(Notification(name: NSText.didChangeNotification, object: textObject))
        }
        return super.textShouldEndEditing(textObject)
    }
}

final class LoomSecureTextInputField: NSSecureTextField, NSTextViewDelegate {
    let filter = LoomAllowFilter()

    func textView(_ textView: NSTextView, shouldChangeTextIn affectedCharRange: NSRange, replacementString: String?) -> Bool {
        filter.shouldChange(self, textView, affectedCharRange, replacementString)
    }

    override func textDidChange(_ notification: Notification) {
        if filter.didChange(notification) { super.textDidChange(notification) }
    }

    override func textShouldEndEditing(_ textObject: NSText) -> Bool {
        if filter.finishComposition(textObject) {
            super.textDidChange(Notification(name: NSText.didChangeNotification, object: textObject))
        }
        return super.textShouldEndEditing(textObject)
    }
}

extension LoomMultilineField {
    static func lineHeight(_ font: LoomFont) -> CGFloat {
        NSLayoutManager().defaultLineHeight(for: font)
    }

    static func lines(_ text: String, font: LoomFont, width: CGFloat, limit: Int) -> Int {
        guard !text.isEmpty else { return 1 }
        let storage = NSTextStorage(string: text, attributes: [.font: font])
        let manager = NSLayoutManager()
        let container = NSTextContainer(size: CGSize(width: max(1, width), height: .greatestFiniteMagnitude))
        container.lineFragmentPadding = 0
        manager.addTextContainer(container)
        storage.addLayoutManager(manager)
        manager.ensureLayout(for: container)
        var used = manager.usedRect(for: container).height
        if manager.extraLineFragmentTextContainer != nil { used = max(used, manager.extraLineFragmentRect.maxY) }
        return LoomFieldLines.count(filling: used, lineHeight: lineHeight(font), limit: limit)
    }

    static func configure(_ field: NSTextField, multiline: Bool) {
        field.cell?.usesSingleLineMode = !multiline
        field.cell?.isScrollable = !multiline
        field.cell?.wraps = multiline
        field.lineBreakMode = multiline ? .byWordWrapping : .byClipping
    }

    static func insertsNewline(_ selector: Selector, modifiers: NSEvent.ModifierFlags) -> Bool {
        if selector == #selector(NSResponder.insertNewlineIgnoringFieldEditor(_:)) || selector == #selector(NSResponder.insertLineBreak(_:)) { return true }
        return selector == #selector(NSResponder.insertNewline(_:)) && !modifiers.intersection([.shift, .option]).isEmpty
    }
}

public extension LoomSplitSidebarSide {
    func isRight(in direction: NSUserInterfaceLayoutDirection) -> Bool {
        isRight(rightToLeft: direction == .rightToLeft)
    }
}

public typealias LoomSplitCursor = NSCursor

extension LoomSplit.Host {
    private struct WeakLiveResizeView {
        weak var view: LoomView?
    }

    func beginHandleLiveResize(in view: LoomView) {
        guard endResize == nil, view.window?.inLiveResize != true else { return }
        var views: [WeakLiveResizeView] = []
        func collect(_ parent: NSView) {
            for subview in parent.subviews {
                if let loom = subview as? LoomView { views.append(WeakLiveResizeView(view: loom)) }
                collect(subview)
            }
        }
        collect(view)
        endResize = {
            for entry in views { entry.view?.viewDidEndLiveResize() }
        }
        for entry in views { entry.view?.viewWillStartLiveResize() }
    }

    static let leftCursor = NSCursor.resizeLeft, rightCursor = NSCursor.resizeRight
    static var reducesMotion: Bool { LoomAccessibilityDisplay.reduceMotion() }

    static func position(_ view: NSView) -> CGPoint? { view.layer?.position }
    static func movingPosition(_ view: NSView) -> CGPoint? { view.layer?.presentation()?.position }
    static func isShowing(_ window: NSWindow) -> Bool { window.occlusionState.contains(.visible) }
    func roundTrailing(_ radius: CGFloat) { trailingContainer.layer?.cornerRadius = radius }

    func slide(_ view: NSView, from previous: CGPoint, _ metrics: LoomRecord) {
        guard let layer = view.layer else { return }
        guard layer.position != previous else {
            layer.removeAnimation(forKey: "loomSidebarSide")
            return
        }
        let motion = CABasicAnimation("position", from: NSValue(point: previous), to: NSValue(point: layer.position), seconds: metrics.dimension("slide"), curve: .init(name: .init(rawValue: metrics.layoutName("sidebarCurve"))))
        layer.add(motion, forKey: "loomSidebarSide")
    }
}

extension LoomSplit {
    public var userInterfaceLayoutDirection: NSUserInterfaceLayoutDirection {
        get { rightToLeft ? .rightToLeft : .leftToRight }
        set {
            host.explicitRightToLeft = newValue == .rightToLeft
            needsLayout = true
        }
    }

    func configurePlatformHost() {
        view.userInterfaceLayoutDirection = .leftToRight
        view.pointerCursor = { [weak self] point in self?.hoverCursor(at: point) }
        view.firstMouse = { [weak self] event in self?.acceptsFirstMouse(for: event) ?? false }
        view.hostAccessibilityChildren = { [weak self] fallback in self?.accessibilityChildren() ?? fallback() }
        host.trailingContainer.clipsContent(true)
    }

    private func accessibilityChildren() -> [Any]? {
        let panes = entries.compactMap { entry -> NSView? in
            guard let pane = entry.pane, pane.splitPaneIsLoaded else { return nil }
            let paneView = pane.splitPaneView
            return paneView.superview === view ? paneView : nil
        }
        let rest = view.subviews.filter { subview in !panes.contains { $0 === subview } }
        return NSAccessibility.unignoredChildren(from: panes + rest)
    }

    private func acceptsFirstMouse(for event: NSEvent?) -> Bool {
        guard let event else { return false }
        let point = view.convert(event.locationInWindow, from: nil)
        return inHandle(point) || backdropFrame?.contains(point) == true
    }

    func showResizeCursor() { resizeCursor.set() }
}

extension LoomSections.Host {
    func stop(_ index: Int) {
        contents[index]?.layer?.removeAnimation(forKey: "position")
    }

    func settlingX(_ index: Int) -> CGFloat? {
        guard let layer = contents[index]?.layer, layer.animation(forKey: "position") != nil else { return nil }
        return layer.presentation()?.frame.minX
    }

    func move(_ index: Int, to origin: CGPoint, completion: ((Bool) -> Void)? = nil) {
        guard let content = contents[index] else { return }
        var from = content.frame.origin
        if let layer = content.layer, layer.animation(forKey: "position") != nil, let p = layer.presentation() { from = p.frame.origin }
        content.layer?.removeAnimation(forKey: "position")
        content.setFrameOrigin(origin)
        guard from != origin, let layer = content.layer else { completion?(true); return }
        let slide = CASpringAnimation.slide("position", from: NSValue(point: from), to: NSValue(point: origin), playedIn: LoomSections.settleDuration)
        slide.fillMode = .forwards
        slide.delegate = completion.map(LoomAnimationCompletion.init)
        layer.add(slide, forKey: "position")
    }

    func preservePositionAnimation(from previous: NSView?, to content: NSView, placement: SectionPages.Placement) {
        if let running = previous?.layer?.animation(forKey: "position"),
           LoomSectionsPlan.shouldPreserveRunningAnimation(isDetached: placement == .detached, hasRunningAnimation: true),
           let layer = content.layer {
            layer.add(running, forKey: "position")
        }
    }
}

extension LoomSections {
    public var userInterfaceLayoutDirection: NSUserInterfaceLayoutDirection {
        get { rightToLeft ? .rightToLeft : .leftToRight }
        set {
            host.explicitRightToLeft = newValue == .rightToLeft
            view.needsLayout = true
        }
    }

    func configurePlatformHost() {
        view.hostHitTest = { [weak self] point, fallback in self?.hitTest(point, fallback) ?? fallback() }
        view.hostAccessibilityChildren = { [weak self] fallback in self?.accessibilityChildren() ?? fallback() }
        guard hostsContent else { return }
        view.hostAccessibilityHitTest = { [weak self] point, fallback in
            guard let self, LoomSectionsPlan.shouldHandleAccessibilityHit(hasWindow: self.isInWindow, pageOrderCount: self.pages.order.count) else { return fallback() }
            guard let selected = self.host.contents[self.selectedIndex], selected.superview === self.view,
                  selected.accessibilityFrame().contains(point) else {
                return self.view.accessibilityHitFallback?(point) ?? self.view
            }
            return selected.accessibilityHitTest(point) ?? selected
        }
    }

    private func hitTest(_ point: NSPoint, _ fallback: () -> NSView?) -> NSView? {
        guard hostsContent, let hit = fallback() else { return fallback() }
        guard let index = page(containing: hit), index != selectedIndex else { return hit }
        let local = view.superview.map { view.convert(point, from: $0) } ?? point
        if let selected = host.contents[selectedIndex], selected.superview === view, let inner = selected.hitTest(local) { return inner }
        return view
    }

    private func page(containing hit: NSView) -> Int? {
        var current: NSView? = hit
        while let candidate = current, candidate !== view {
            if candidate.superview === view { return pages.order.first { host.contents[$0] === candidate } }
            current = candidate.superview
        }
        return nil
    }

    private func accessibilityChildren() -> [Any] {
        let shown = pages.order.compactMap { index -> NSView? in
            guard let content = host.contents[index], content.superview === view, !hostsContent || index == selectedIndex else { return nil }
            return content
        }
        return NSAccessibility.unignoredChildren(from: view.subviews.filter { subview in shown.contains { $0 === subview } })
    }
}

public class LoomTokenInputHost: NSObject {
    public weak var host: NSView?
    let input = LoomSingleLineEditor.make()
    fileprivate let editor = LoomSingleLineEditor()
    var toolTipTags: [NSView.ToolTipTag] = []
    var inputClip: CALayer?
    var onCommand: ((Selector) -> Bool)?
    public var query: String { input.string }
    public var responder: NSResponder? { input }

    static let noActions: [String: CAAction] = ["position": NSNull(), "bounds": NSNull(), "opacity": NSNull(), "contents": NSNull(), "hidden": NSNull(), "backgroundColor": NSNull(), "sublayers": NSNull(), "onOrderIn": NSNull(), "onOrderOut": NSNull()]
}

extension LoomTokenizedView: NSTextViewDelegate {
    final class TokenLayer: CALayer {
        var token: LoomInputToken
        let title = CALayer()
        let clear = CALayer()
        var fresh = true
        var isSelected = false
        var isFailed = false
        var toolTip: NSString?

        init(_ token: LoomInputToken) {
            self.token = token
            super.init()
        }

        override init(layer: Any) {
            let other = layer as? TokenLayer
            token = other?.token ?? LoomInputToken(id: 0, title: "")
            super.init(layer: layer)
        }

        required init?(coder: NSCoder) {
            fatalError("init(coder:) has not been implemented")
        }

        func animatePop(appearing: Bool) {
            let popped = CATransform3D(LoomTokenMotion.popped(bounds.size))
            let from = appearing ? popped : presentation()?.transform ?? transform
            let to = appearing ? CATransform3DIdentity : popped
            if !appearing { transform = to }
            let curve = appearing ? LoomTokenMotion.spring : LoomTokenMotion.shrink
            add(curve.animation(keyPath: "transform", from: NSValue(caTransform3D: from), to: NSValue(caTransform3D: to)), forKey: "transform")
        }
    }

    public func install(in view: NSView) {
        host = view
        layerFollowsFrame = true
        view.wantsLayer = true
        view.layer?.addSublayer(layer)
        view.addSubview(input)
        placeLayer()
        placeInput()
    }

    func attach(to superlayer: CALayer, in view: NSView) {
        host = view
        layerFollowsFrame = false
        if layer.superlayer !== superlayer || superlayer.sublayers?.last !== layer { superlayer.addSublayer(layer) }
        placeLayer()
    }

    public func detach() {
        removeToolTips()
        layer.removeFromSuperlayer()
        if layerFollowsFrame { input.removeFromSuperview() }
        host = nil
    }

    private var window: NSWindow? { host?.window ?? input.window }

    var scale: CGFloat { window?.loomRasterScale ?? NSScreen.main?.backingScaleFactor ?? 2 }

    func placeInput() {
        let local = inputFrame.offsetBy(dx: 0, dy: -scrollY)
        let target = local.offsetBy(dx: frame.minX, dy: frame.minY)
        if input.frame != target { input.frame = target }
        revealCaret()
        guard let visible = LoomTokenFlow.clip(of: local, in: scrolling.size) else {
            if inputClip != nil {
                input.layer?.mask = nil
                inputClip = nil
            }
            return
        }
        input.wantsLayer = true
        let clip = inputClip ?? CALayer()
        clip.actions = LoomTokenizedView.noActions
        clip.backgroundColor = CGColor(gray: 0, alpha: 1)
        clip.frame = visible
        if inputClip == nil {
            inputClip = clip
            input.layer?.mask = clip
        }
    }

    private func revealCaret() {
        guard let manager = input.layoutManager, let container = input.textContainer, let text = input.textStorage else { return }
        let width = input.frame.width, padding = container.lineFragmentPadding
        let length = LoomTokenCaret.lineWidth(text: text.size().width, visible: width, padding: padding)
        if container.size.width != length { container.size.width = length }
        let character = caret.character(in: input.selectedRange(), focused: input.window?.firstResponder === input, length: text.length)
        let glyphs = manager.glyphRange(forCharacterRange: character, actualCharacterRange: nil)
        let offset = LoomTokenCaret.offset(showing: manager.boundingRect(forGlyphRange: glyphs, in: container), padding: padding,
                                           from: -input.textContainerInset.width, visible: width, line: length)
        if input.textContainerInset.width != -offset { input.textContainerInset.width = -offset }
    }

    func configureInput() {
        input.delegate = self
        editor.onBecome = { [weak self] in self?.setFocused(true) }
        input.textContainer?.widthTracksTextView = false
        input.clipsToBounds = true
        editor.onResign = { [weak self] in self?.setFocused(false) }
        editor.onBackingChange = { [weak self] in self?.backingPropertiesChanged() }
        editor.bind(input)
    }

    func updateEditorState() {
        input.isEditable = isEnabled
        input.isSelectable = isEnabled
        if !isEnabled {
            press.cancel()
            selectedIndex = nil
            if let window = input.window, window.firstResponder === input { window.makeFirstResponder(nil) }
        }
    }

    func styleInput() {
        input.font = style.inputFont
        input.textColor = style.textColor.native
        input.insertionPointColor = style.textColor.native
        updateAccessibility()
    }

    func updateAccessibility() {
        input.setAccessibilityLabel(label.isEmpty ? style.placeholder : label)
        input.setAccessibilityPlaceholderValue(style.placeholder)
    }

    func postLayoutChange() {
        if let host { NSAccessibility.post(element: host, notification: .layoutChanged) }
    }

    func highlightedRed() -> CGColor {
        var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
        (style.redColor.native.usingColorSpace(.sRGB) ?? style.redColor.native).getRed(&r, green: &g, blue: &b, alpha: &a)
        return NSColor(red: LoomTokenInk.lighter(r), green: LoomTokenInk.lighter(g), blue: LoomTokenInk.lighter(b), alpha: a).cgColor
    }

    static let pad = NSEdgeInsets(top: 3, left: 2, bottom: 3, right: 2)

    static func padded(_ frame: NSRect) -> NSRect {
        NSRect(x: frame.minX - pad.left, y: frame.minY - pad.top, width: frame.width + pad.left + pad.right, height: frame.height + pad.top + pad.bottom)
    }

    static func line(_ string: String, font: LoomFont, color: CGColor?, maxWidth: CGFloat) -> (line: CTLine, width: CGFloat, fullWidth: CGFloat) {
        var line = LoomCoreTextBackend.line(string, font: font, ink: color)
        let fullWidth = LoomTypesetter.lineWidth(line)
        var width = fullWidth
        if width > maxWidth {
            let token = LoomCoreTextBackend.line("\u{2026}", font: font, ink: color)
            if let cut = CTLineCreateTruncatedLine(line, Double(maxWidth), .end, token) {
                line = cut
                width = min(maxWidth, LoomTypesetter.lineWidth(line))
            }
        }
        return (line, ceil(width), fullWidth)
    }

    static func lineHeight(_ font: LoomFont) -> (height: CGFloat, baseline: CGFloat) {
        let ctFont = font as CTFont
        let lineHeight = floor(CTFontGetAscent(ctFont) + CTFontGetDescent(ctFont))
        let spacing = floor(lineHeight * 0.12)
        return (lineHeight + spacing, floor(lineHeight - spacing * 2) + LoomTextBaseline.lift(font, lineHeight: lineHeight, spacing: spacing))
    }

    static func lineImage(_ string: String, font: LoomFont, color: CGColor, maxWidth: CGFloat, scale: CGFloat) -> TitleRaster {
        let (line, width, fullWidth) = LoomTokenizedView.line(string, font: font, color: color, maxWidth: maxWidth)
        let metrics = lineHeight(font)
        let baseline = metrics.baseline
        let size = NSSize(width: width, height: metrics.height)
        let full = padded(NSRect(origin: .zero, size: size)).size
        let pw = Int((full.width * scale).rounded()), ph = Int((full.height * scale).rounded())
        guard pw > 0, ph > 0, let ctx = LoomRasterSpace.context(width: pw, height: ph) else {
            return TitleRaster(image: nil, size: size, fittingWidth: nil)
        }
        ctx.scaleBy(x: scale, y: scale)
        ctx.configureGlyphs(smooth: scale == 1)
        ctx.textMatrix = .identity
        ctx.textPosition = CGPoint(x: pad.left, y: pad.bottom + size.height - baseline)
        CTLineDraw(line, ctx)
        let image = ctx.makeImage()
        let fittingWidth = image != nil && fullWidth <= maxWidth ? fullWidth : nil
        return TitleRaster(image: image, size: size, fittingWidth: fittingWidth)
    }

    func shake(_ t: TokenLayer) {
        LoomView.addShake(to: t)
    }

    public func addTooltip(for id: Int64, text: String) {
        guard let t = tokenLayers.first(where: { $0.token.id == id }) else { return }
        t.toolTip = text as NSString?
        updateToolTips()
    }

    private func removeToolTips() {
        for tag in toolTipTags { host?.removeToolTip(tag) }
        toolTipTags = []
    }

    func updateToolTips() {
        removeToolTips()
        guard let host else { return }
        for t in tokenLayers {
            if let owner = t.toolTip {
                let tag = host.addToolTip(hostRect(t.frame), owner: owner, userData: nil)
                toolTipTags.append(tag)
            }
        }
    }

    public static func height(titles: [String], width: CGFloat, font: LoomFont = .systemFont(ofSize: 14)) -> CGFloat {
        let widths = titles.lazy.map { line($0, font: font, color: nil, maxWidth: width - 40).width + LoomTokenFlow.tokenChrome }
        return min(LoomTokenFlow.layout(widths: widths, width: width, heightOnly: true).contentHeight, LoomTokenFlow.maximumHeight)
    }

    func move(_ l: CALayer, to p: NSPoint, _ move: LoomTokenMotion.Move) {
        guard l.position != p else { return }
        let from = l.presentation()?.position ?? l.position
        l.position = p
        guard move != .jump else { return }
        let curve = move == .spring ? LoomTokenMotion.spring : LoomTokenMotion.ease
        l.add(curve.animation(keyPath: "position", from: NSValue(point: from), to: NSValue(point: p)), forKey: "position")
    }

    func animateBounds(_ target: CALayer, from: CGRect) {
        let animation = LoomTokenMotion.ease.animation(keyPath: "bounds", from: NSValue(rect: from), to: NSValue(rect: target.bounds))
        target.add(animation, forKey: "bounds")
    }

    @discardableResult
    public func scrollWheel(with event: NSEvent) -> Bool {
        guard isEnabled, scrolls else { return false }
        scroll(to: scrolling.wheelTarget(event.scrollingDeltaY, precise: event.hasPreciseScrollingDeltas))
        return true
    }

    func clearInput() {
        if !input.string.isEmpty { input.string = "" }
        textChanged()
    }

    private func textChanged() {
        showPlaceholder()
        revealCaret()
        if input.window?.firstResponder === input { setFocused(true) }
        onText?(input.string)
        selectedIndex = nil
    }

    public func setString(_ string: String) {
        input.string = string
        textChanged()
    }

    public func textView(_ textView: NSTextView, shouldChangeTextIn affectedCharRange: NSRange, replacementString: String?) -> Bool {
        replacementString.flatMap(LoomSingleLine.joined)?.isEmpty != true
    }

    public func textDidChange(_ notification: Notification) {
        LoomSingleLineEditor.normalize(input)
        textChanged()
        scroll(to: contentHeight)
    }

    public func textViewDidChangeSelection(_ notification: Notification) {
        if input.hasMarkedText() { showPlaceholder() }
        let previous = notification.userInfo?["NSOldSelectedCharacterRange"] as? NSRange
        caret.moved(from: previous, to: input.selectedRange())
        revealCaret()
    }

    public func textView(_ textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        isEnabled && onCommand?(commandSelector) == true || perform(command: commandSelector)
    }

    @discardableResult
    public func perform(command: Selector) -> Bool {
        let key: LoomTokenStep.Key?
        switch command {
        case #selector(NSResponder.moveLeft(_:)): key = selectedIndex == nil && LoomWritingDirection.resolvesRightToLeft(input.string) ? nil : .left
        case #selector(NSResponder.moveRight(_:)): key = .right
        case #selector(NSResponder.deleteBackward(_:)): key = .deleteBackward
        case #selector(NSResponder.insertNewline(_:)): key = .insertNewline
        default: key = nil
        }
        let step = LoomTokenStep(key, enabled: isEnabled, text: input.selectedRange(), selected: selectedIndex, count: tokens.count, removesAtStart: onDeleteAtStart != nil)
        apply(step.action)
        return step.handled
    }

    private func apply(_ action: LoomTokenStep.Action) {
        switch action {
        case .keep: break
        case let .select(index): selectedIndex = index
        case .edit:
            selectedIndex = nil
            input.setSelectedRange(NSRange(location: (input.string as NSString).length, length: 0))
        case let .remove(index):
            removeTokens([tokens[index].id], animated: true)
            apply(LoomTokenStep.afterRemoving(index, count: tokens.count))
        case .removeAtStart: onDeleteAtStart?()
        }
    }

    public func focus() {
        guard isEnabled else { return }
        input.window?.makeFirstResponder(input)
    }

    public func accessibilityChildren(parent: NSView) -> [Any] {
        var children: [Any] = tokenLayers.map { t in
            let e = LoomTokenAccessibility()
            e.setAccessibilityRole(.button)
            e.setAccessibilityParent(parent)
            e.field = self
            e.token = t
            return e
        }
        children.append(input)
        return children
    }
}

final class LoomTokenAccessibility: NSAccessibilityElement {
    weak var field: LoomTokenizedView?
    weak var token: LoomTokenizedView.TokenLayer?

    override func accessibilityLabel() -> String? { token?.token.title }
    override func isAccessibilitySelected() -> Bool { token?.isSelected == true }

    override func accessibilityFrame() -> NSRect {
        guard let field, let host = field.host, let token, token.superlayer != nil, token.opacity > 0 else { return .zero }
        guard let visible = field.visibleRect(token.frame) else { return .zero }
        return NSAccessibility.screenRect(fromView: host, rect: visible)
    }
}

extension LoomView {
    func tokenField(at p: CGPoint) -> LoomTokenizedView? {
        guard tokenFieldControls > 0, let e = uncoveredControl(.tokenField, at: p) else { return nil }
        return (natives[ObjectIdentifier(e)] as? LoomTokenFieldControl)?.field
    }

    func tokenFieldPoint(_ field: LoomTokenizedView, _ p: CGPoint) -> CGPoint {
        field.localPoint(field.input.superview.map { convert(p, to: $0) } ?? p)
    }

    func tokenFieldMouseDown(_ p: CGPoint) -> Bool {
        guard let field = tokenField(at: p) else { return false }
        tokenFieldTracking = field
        field.mouseDown(at: tokenFieldPoint(field, p))
        return true
    }

    func tokenFieldMouseUp(_ p: CGPoint) -> Bool {
        guard let field = tokenFieldTracking else { return false }
        tokenFieldTracking = nil
        field.mouseUp(at: tokenFieldPoint(field, p))
        return true
    }

    func tokenFieldScrollWheel(_ event: NSEvent) -> Bool {
        guard tokenFieldControls > 0, let field = tokenField(at: convert(event.locationInWindow, from: nil)) else { return false }
        return field.scrollWheel(with: event)
    }

    public func tokenRect(_ e: Element, token id: Int64) -> CGRect? {
        guard let field = (natives[ObjectIdentifier(e)] as? LoomTokenFieldControl)?.field, let rect = field.hostRect(forToken: id) else { return nil }
        return field.input.superview.map { convert(rect, from: $0) } ?? rect
    }
}
