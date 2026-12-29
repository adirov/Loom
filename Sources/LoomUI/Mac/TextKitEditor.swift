import AppKit
import LoomCore
import LoomCoreAnimationCA

public final class LoomTextKitEditor: LoomTextEditor, LoomDocumentTextInput {
    private let textKit: TextKitLayout
    private let undoHistory: EditorUndoManager

    public var textStorage: NSTextStorage { textKit.storage }
    public var layoutManager: NSLayoutManager { textKit.manager }
    public var textContainer: NSTextContainer { textKit.container }
    public var caretColor = NSColor.textColor { didSet { refresh() } }
    public var selectionColor = NSColor.selectedTextBackgroundColor { didSet { refresh() } }
    public var pasteboard = NSPasteboard.general

    public var commandHandler: ((Selector, Any?) -> Bool)?
    public var commandValidator: ((Selector) -> Bool?)?
    public var menuProvider: ((NSEvent) -> NSMenu?)?
    public var showsStandardMenu = true
    public var usesCalibratedTextDrawing = false { didSet { refresh() } }
    public var backgroundColor: NSColor? { didSet { applyBackground() } }
    public var menuConfigurator: ((NSMenu) -> NSMenu?)?
    public var acceptsTextServices = true
    public var spellingMarkColor = NSColor.systemRed { didSet { refresh() } }
    public var grammarMarkColor = NSColor.systemGreen { didSet { refresh() } }
    public var textChecker: (String, NSRange, NSTextCheckingTypes, Int) -> [NSTextCheckingResult] = { text, range, types, tag in
        NSSpellChecker.shared.check(text, range: range, types: types, options: nil, inSpellDocumentWithTag: tag, orthography: nil, wordCount: nil)
    }
    public var spellingGuesses: (String, NSRange, Int) -> [String] = { text, range, tag in
        NSSpellChecker.shared.guesses(forWordRange: range, in: text, language: nil, inSpellDocumentWithTag: tag) ?? []
    }
    public var onProcessEditing: ((NSTextStorageEditActions, NSRange, Int) -> Void)?
    public var pressHandler: ((NSEvent, CGPoint, () -> Bool) -> Bool)?
    public var pasteboardHandler: ((NSPasteboard) -> Bool)?
    public var firstMouseHandler: ((NSEvent, CGPoint) -> Bool)?

    public var markedAttributes: [NSAttributedString.Key] { [.underlineStyle, .markedClauseSegment] }
    public var undoManager: UndoManager? { undoHistory }

    var spellDocumentTag: Int?
    private let insertionPoint = LoomActionlessCALayer()

    public init(attributes: [NSAttributedString.Key: Any] = [.font: LoomFont.systemFont(ofSize: LoomFont.systemFontSize), .foregroundColor: NSColor.textColor], textContainer: NSTextContainer? = nil) {
        textKit = TextKitLayout(textContainer)
        undoHistory = EditorUndoManager()
        undoHistory.groupsByEvent = false
        undoHistory.levelsOfUndo = TextEditorUndoStack.limit
        super.init(textKit, history: undoHistory, attributes: attributes, substitutions: .init(
            quote: NSSpellChecker.isAutomaticQuoteSubstitutionEnabled,
            dash: NSSpellChecker.isAutomaticDashSubstitutionEnabled,
            correction: NSSpellChecker.isAutomaticSpellingCorrectionEnabled,
            replacement: NSSpellChecker.isAutomaticTextReplacementEnabled
        ))
        textStorage.delegate = self
    }

    deinit {
        insertionPoint.removeFromSuperlayer()
        if let spellDocumentTag { NSSpellChecker.shared.closeSpellDocument(withTag: spellDocumentTag) }
    }

    override func didAttach(to _: LoomView) {
        Self.registerServiceTypes()
        applyBackground()
    }

    func applyBackground() {
        guard let view else { return }
        if backgroundColor != nil { view.wantsLayer = true }
        view.layer?.backgroundColor = backgroundColor?.cgColor
    }

    override func didDetach(from view: LoomView) {
        insertionPoint.removeFromSuperlayer()
        view.setContextualPaint(nil)
        if backgroundColor != nil { view.layer?.backgroundColor = nil }
    }

    public func menu(for event: NSEvent) -> NSMenu? {
        if let menuProvider { return menuProvider(event) }
        guard showsStandardMenu else { return nil }
        let menu = standardMenu(for: event)
        return menuConfigurator.map { $0(menu) } ?? menu
    }

    public func validateItem(_ item: NSValidatedUserInterfaceItem) -> Bool? {
        guard let action = item.action else { return nil }
        if let verdict = commandValidator?(action) { return verdict }
        if let state = toggleState(NSStringFromSelector(action)) {
            (item as? NSMenuItem)?.state = state ? .on : .off
            return true
        }
        return allowsCommand(action)
    }

    public func allowsCommand(_ action: Selector) -> Bool? { commandValidator?(action) ?? allowsAction(NSStringFromSelector(action)) }

    public func performCommand(_ action: Selector, sender: Any?) -> Bool {
        commandHandler?(action, sender) == true || performAction(NSStringFromSelector(action), sender: sender)
    }

    public func acceptsFirstMouse(_ event: NSEvent?) -> Bool? {
        guard let event, let view else { return false }
        let point = view.convert(event.locationInWindow, from: nil)
        return firstMouseHandler?(event, point) == true || pointInSelection(point)
    }

    override func routePointer(_ event: LoomInputEvent, at point: CGPoint) -> Bool {
        guard let event = event as? NSEvent else { return press(event, at: point) }
        guard event.type == .leftMouseDown, let pressHandler else { return handlePointer(event, at: point) }
        return pressHandler(event, point) { self.handlePointer(event, at: point) }
    }

    public func handlePointer(_ event: NSEvent, at point: CGPoint) -> Bool { press(event, at: point) }

    override func inputMethodTakes(_ event: LoomInputEvent) -> Bool {
        guard let event = event as? NSEvent else { return false }
        return view?.inputContext?.handleEvent(event) == true
    }

    override func discardInputMethodText() { view?.inputContext?.discardMarkedText() }

    override func scrollEnclosingView(toward event: LoomInputEvent) {
        guard let event = event as? NSEvent else { return }
        _ = view?.autoscroll(with: event)
    }

    override func revealInEnclosingView(_ rect: CGRect) { if let view, view.enclosingScrollView != nil { view.scrollToVisible(rect) } }

    override func announceTextChange() { if let view { NSAccessibility.post(element: view, notification: .valueChanged) } }

    override func announceSelectionChange() { if let view { NSAccessibility.post(element: view, notification: .selectedTextChanged) } }

    public var paint: LoomContextPaint {
        .group(ink(basePaint(selectionRects())) + ink(caretPaint()))
    }

    override func slideCaret(_ offset: CGFloat, _ curve: LoomCurve) {
        insertionPoint.add(curve.animation(keyPath: "position.y", from: offset, to: 0, additive: true), forKey: "position.y")
    }

    override func restartBlink() {
        caretVisible = true
        insertionPoint.removeAnimation(forKey: "blink")
    }

    override func display(_ base: [TextEditorPaint]?, caret: [TextEditorPaint], invalidating area: CGRect?) {
        guard let view else { return }
        if let base {
            let paint = LoomContextPaint.group(ink(base))
            if let area { view.setContextualPaint(paint, invalidating: area) }
            else { view.setContextualPaint(paint) }
        }
        guard case let .caret(place)? = caret.first, let root = view.layer, place.intersects(view.bounds) else {
            insertionPoint.removeFromSuperlayer()
            return
        }
        let rect = place.intersection(view.bounds)
        if insertionPoint.frame != rect { insertionPoint.frame = rect }
        if insertionPoint.backgroundColor != caretColor.cgColor { insertionPoint.backgroundColor = caretColor.cgColor }
        if insertionPoint.superlayer !== root { root.addSublayer(insertionPoint) }
        guard caretBlinkInterval > 0, insertionPoint.animation(forKey: "blink") == nil else { return }
        let blink = CAKeyframeAnimation("opacity", values: [1, 0], times: [0, 0.5, 1], seconds: caretBlinkInterval * 2, mode: .discrete)
        blink.repeatCount = .infinity
        blink.isRemovedOnCompletion = false
        insertionPoint.add(blink, forKey: "blink")
    }

    private func ink(_ items: [TextEditorPaint]) -> [LoomContextPaint] {
        items.map { item in
            switch item {
            case let .selection(rect, focused):
                return .fill(.rect(rect), .appKit(focused ? selectionColor : Self.inactiveSelectionColor))
            case let .text(origin):
                return .text(LoomContextText(layoutManager, container: textContainer, at: origin).calibrated(usesCalibratedTextDrawing))
            case let .flags(mark, dots):
                let path = CGMutablePath()
                for dot in dots { path.addEllipse(in: CGRect(x: dot.origin.x, y: dot.origin.y, width: dot.size.width, height: dot.size.height)) }
                return .fill(.path(path), .appKit(mark == .spelling ? spellingMarkColor : grammarMarkColor))
            case let .caret(rect):
                return .fill(.rect(rect), .appKit(caretColor))
            }
        }
    }

    private static var inactiveSelectionColor: NSColor {
        if #available(macOS 10.14, *) { return .unemphasizedSelectedTextBackgroundColor }
        return .secondarySelectedControlColor
    }

    override var canPaste: Bool {
        pasteboard.availableType(from: [.string, .rtf]) != nil || pasteboardHandler != nil && pasteboard.types?.isEmpty == false
    }

    override func writeCopy(_ text: NSAttributedString) -> Bool {
        pasteboard.clearContents()
        return pasteboard.writeObjects([text])
    }

    override func pasteIsHandled() -> Bool { pasteboardHandler?(pasteboard) == true }
    override func pastedText(rich: Bool) -> NSAttributedString? { readText(from: pasteboard, rich: rich) }

    func readText(from pasteboard: NSPasteboard, rich: Bool) -> NSAttributedString? {
        if rich, let attributed = pasteboard.readObjects(forClasses: [NSAttributedString.self], options: nil)?.first as? NSAttributedString {
            return attributed
        }
        return pasteboard.string(forType: .string).map { NSAttributedString(string: $0, attributes: typingAttributes) }
    }

    override func startDrag(_ range: NSRange, event: LoomInputEvent) {
        guard let view, let event = event as? NSEvent else { return }
        let text = exportedText(in: range), frame = accessibilityRect(for: range)
        let item = NSDraggingItem(pasteboardWriter: text)
        let image = NSImage(size: frame.size, flipped: true) { bounds in
            text.draw(in: bounds)
            return true
        }
        item.setDraggingFrame(frame, contents: image)
        view.beginDraggingSession(with: [item], event: event, source: self)
    }

    override var isSpeaking: Bool { Self.speech?.isSpeaking == true }

    override func checkingResults(in range: NSRange, spelling: Bool, grammar: Bool, typingAt _: Int?) -> [LoomTextCheckingSession.CheckResult] {
        var types: NSTextCheckingTypes = 0
        if spelling { types |= NSTextCheckingResult.CheckingType.spelling.rawValue }
        if grammar { types |= NSTextCheckingResult.CheckingType.grammar.rawValue }
        return textChecker(textStorage.string, range, types, documentTag).compactMap { result in
            switch result.resultType {
            case .spelling: return .spelling(result.range)
            case .grammar:
                return .grammar(range: result.range, details: (result.grammarDetails ?? []).compactMap { ($0["NSGrammarRange"] as? NSValue)?.rangeValue })
            default: return nil
            }
        }
    }

    private static let substitutionTypes: [(LoomTextCheckingSession.SubstitutionKinds, LoomTextCheckingSession.SubstitutionKind, NSTextCheckingResult.CheckingType)] = [
        (.quote, .quote, .quote), (.dash, .dash, .dash), (.correction, .correction, .correction), (.replacement, .replacement, .replacement),
    ]

    override func substitutions(_ kinds: LoomTextCheckingSession.SubstitutionKinds, in range: NSRange) -> [LoomTextCheckingSession.SubstitutionCandidate] {
        let types = Self.substitutionTypes.filter { kinds.contains($0.0) }.reduce(NSTextCheckingTypes(0)) { $0 | $1.2.rawValue }
        return textChecker(textStorage.string, range, types, documentTag).compactMap { result in
            guard let replacement = result.replacementString, let type = Self.substitutionTypes.first(where: { $0.2 == result.resultType }) else { return nil }
            return LoomTextCheckingSession.SubstitutionCandidate(kind: type.1, range: result.range, replacement: replacement)
        }
    }

    override func showMisspelling(_ word: String) { NSSpellChecker.shared.updateSpellingPanel(withMisspelledWord: word) }

    override func performHostAction(_ name: String, sender: Any?) -> Bool {
        switch name {
        case "showGuessPanel:":
            NSSpellChecker.shared.spellingPanel.orderFront(sender)
            _ = selectNextMisspelling()
        case "ignoreSpelling:": ignoreSpelling(sender)
        case "learnSpelling:": learnSpelling(sender)
        case "changeSpelling:": changeSpelling(sender)
        case "orderFrontSubstitutionsPanel:": NSSpellChecker.shared.substitutionsPanel.orderFront(sender)
        case "startSpeaking:":
            guard textStorage.length > 0 else { return false }
            let speech = Self.speech ?? NSSpeechSynthesizer()
            Self.speech = speech
            return speech.startSpeaking(selection.length > 0 ? plainString(in: selection) : string)
        case "stopSpeaking:": Self.speech?.stopSpeaking()
        case "lookUpInDictionary:": return lookUp(sender)
        default: return false
        }
        return true
    }
}

final class EditorUndoManager: UndoManager, TextEditorHistory {
    var closesPendingGroup: (() -> Void)?
    var hasPendingGroup: (() -> Bool)?
    var allowsChanges: (() -> Bool)?
    var didApply: (() -> Void)?

    override var canUndo: Bool { allowsChanges?() != false && (hasPendingGroup?() == true || super.canUndo) }

    override var canRedo: Bool { allowsChanges?() != false && super.canRedo }

    private var applying = false

    private func apply(_ action: () -> Void) {
        guard allowsChanges?() != false else { return }
        closesPendingGroup?()
        let outermost = !applying
        applying = true
        action()
        if outermost {
            applying = false
            didApply?()
        }
    }

    override func undo() { apply { super.undo() } }
    override func redo() { apply { super.redo() } }
    override func undoNestedGroup() { apply { super.undoNestedGroup() } }

    func register(for editor: LoomTextEditor, _ action: @escaping (LoomTextEditor) -> Void) {
        registerUndo(withTarget: editor, handler: action)
    }

    func removeActions(of editor: LoomTextEditor) { removeAllActions(withTarget: editor) }
}
