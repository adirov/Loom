import AppKit
import LoomCore

extension LoomTextKitEditor {
    var documentTag: Int {
        if let spellDocumentTag { return spellDocumentTag }
        let tag = NSSpellChecker.uniqueSpellDocumentTag()
        spellDocumentTag = tag
        return tag
    }

    @objc func toggleContinuousSpellChecking(_ sender: Any?) { _ = performTextAction("toggleContinuousSpellChecking:") }
    @objc func toggleGrammarChecking(_ sender: Any?) { _ = performTextAction("toggleGrammarChecking:") }
    @objc func toggleAutomaticSpellingCorrection(_ sender: Any?) { _ = performTextAction("toggleAutomaticSpellingCorrection:") }
    @objc func toggleAutomaticQuoteSubstitution(_ sender: Any?) { _ = performTextAction("toggleAutomaticQuoteSubstitution:") }
    @objc func toggleAutomaticDashSubstitution(_ sender: Any?) { _ = performTextAction("toggleAutomaticDashSubstitution:") }
    @objc func toggleAutomaticTextReplacement(_ sender: Any?) { _ = performTextAction("toggleAutomaticTextReplacement:") }

    @objc func applySpellingGuess(_ sender: Any?) {
        if let choice = choice(sender) { apply(choice) }
    }

    @objc func ignoreSpelling(_ sender: Any?) {
        guard let word = chosenWord(sender) else { return }
        NSSpellChecker.shared.ignoreWord(word, inSpellDocumentWithTag: documentTag)
        checkTextNow()
    }

    @objc func learnSpelling(_ sender: Any?) {
        guard let word = chosenWord(sender) else { return }
        NSSpellChecker.shared.learnWord(word)
        checkTextNow()
    }

    @objc func changeSpelling(_ sender: Any?) {
        guard isEditable, selection.length > 0, let source = sender as? NSObject, source.responds(to: NSSelectorFromString("selectedCell")),
              let replacement = source.value(forKeyPath: "selectedCell.stringValue") as? String, !replacement.isEmpty else { return }
        _ = replace(selection, keepingStyleIn: replacement)
    }

    @objc func lookUpInDictionary(_ sender: Any?) {
        _ = lookUp(sender)
    }

    private func choice(_ sender: Any?) -> TextEditorSpellingChoice? {
        (sender as? NSMenuItem)?.representedObject as? TextEditorSpellingChoice
    }

    private func chosenWord(_ sender: Any?) -> String? {
        if let choice = choice(sender) { return choice.word }
        return selection.length > 0 ? characters.substring(with: selection) : nil
    }

    func lookUp(_ sender: Any?) -> Bool {
        guard let view else { return false }
        let range = choice(sender)?.range ?? (selection.length > 0 ? selection : wordRange(at: head))
        guard range.length > 0, NSMaxRange(range) <= length else { return false }
        let line = lines.line(at: range.location).rect
        let origin = lines.glyphOrigin(at: range.location)
        let baseline = CGPoint(x: line.minX + origin.x + textInset.width, y: line.minY + origin.y + textOriginY)
        view.showDefinition(for: textStorage.attributedSubstring(from: range), at: baseline)
        return true
    }
}

extension LoomTextKitEditor: NSTextStorageDelegate {
    public func textStorage(_ textStorage: NSTextStorage, didProcessEditing editedMask: NSTextStorageEditActions, range editedRange: NSRange, changeInLength delta: Int) {
        processEdit(range: editedRange, delta: delta, characters: editedMask.contains(.editedCharacters), attributes: editedMask.contains(.editedAttributes)) {
            onProcessEditing?(editedMask, editedRange, delta)
        }
    }
}

extension LoomTextKitEditor {
    static let stockMenuTitles: [String: String] = {
        var titles: [String: String] = [:]
        func collect(_ menu: NSMenu) {
            for item in menu.items {
                if let submenu = item.submenu {
                    if let first = submenu.items.first(where: { $0.action != nil }), let action = first.action {
                        titles["menu:" + NSStringFromSelector(action)] = item.title
                    }
                    collect(submenu)
                } else if let action = item.action {
                    titles[NSStringFromSelector(action)] = titles[NSStringFromSelector(action)] ?? item.title
                }
            }
        }
        if let menu = NSTextView.defaultMenu { collect(menu) }
        return titles
    }()

    static let appKitBundle = Bundle(identifier: "com.apple.AppKit")
    static var speech: NSSpeechSynthesizer?

    static func stockTitle(_ key: String, _ fallback: String) -> String {
        stockMenuTitles[key] ?? fallback
    }

    static func lookUpTitle(_ word: String) -> String {
        let format = appKitBundle?.localizedString(forKey: "Look Up \u{201C}%@\u{201D}", value: "Look Up \u{201C}%@\u{201D}", table: "MenuCommands") ?? "Look Up \u{201C}%@\u{201D}"
        return String(format: format, word)
    }

    public func standardMenu(for event: NSEvent?) -> NSMenu {
        let point = event.flatMap { event in view.map { $0.convert(event.locationInWindow, from: nil) } }
        var menu = self.menu(at: point, guesses: { spellingGuesses(textStorage.string, $0, documentTag) }, lookUpTitle: Self.lookUpTitle)
        if #available(macOS 13.0, *) { menu.sharesSelection = selection.length > 0 }
        return nativeMenu(menu.items)
    }

    private func nativeMenu(_ items: [TextEditorMenuItem], title: String = "") -> NSMenu {
        let menu = NSMenu(title: title)
        for item in items { menu.addItem(nativeItem(item)) }
        return menu
    }

    private func nativeItem(_ item: TextEditorMenuItem) -> NSMenuItem {
        switch item {
        case .separator:
            return .separator()
        case .share:
            guard #available(macOS 13.0, *) else { return .separator() }
            return NSSharingServicePicker(items: [plainString(in: selection)]).standardShareMenuItem
        case let .note(title):
            let note = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            note.isEnabled = false
            return note
        case let .command(fallback, action):
            return commandItem(Self.stockTitle(action, fallback), action)
        case let .choice(title, action, choice):
            let command = commandItem(title, action)
            command.target = self
            command.representedObject = choice
            return command
        case let .submenu(fallback, action, items):
            let title = Self.stockTitle("menu:" + action, fallback)
            let submenu = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            submenu.submenu = nativeMenu(items, title: title)
            return submenu
        }
    }

    private func commandItem(_ title: String, _ action: String) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: NSSelectorFromString(action), keyEquivalent: "")
        if let state = toggleState(action) { item.state = state ? .on : .off }
        return item
    }
}
