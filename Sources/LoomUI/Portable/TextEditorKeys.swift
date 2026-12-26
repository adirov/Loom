import LoomCore

enum TextEditorKeys {
    static func command(for event: LoomInputEvent, on platform: LoomSystem = .current) -> String? {
        let modifiers = event.eventModifiers, mac = platform == .mac
        let main = modifiers.contains(.command)
        let word = modifiers.contains(.option) || main && !mac
        if main, mac || !modifiers.contains(.option), let letter = event.charactersIgnoringModifiers?.lowercased(), let command = shortcut(letter, shift: modifiers.contains(.shift)) { return command }
        func move(_ name: String) -> String { name + (modifiers.contains(.shift) ? "AndModifySelection:" : ":") }
        switch LoomKeyNames.navigation(event.keyCode) {
        case "left": return move(word ? "moveWordLeft" : main ? "moveToLeftEndOfLine" : "moveLeft")
        case "right": return move(word ? "moveWordRight" : main ? "moveToRightEndOfLine" : "moveRight")
        case "up": return move(!main ? "moveUp" : platform == .windows ? "moveParagraphBackward" : "moveToBeginningOfDocument")
        case "down": return move(!main ? "moveDown" : platform == .windows ? "moveToNextParagraph" : "moveToEndOfDocument")
        case "home": return move(main ? "moveToBeginningOfDocument" : "moveToBeginningOfLine")
        case "end": return move(main ? "moveToEndOfDocument" : "moveToEndOfLine")
        case "pageUp": return move("pageUp")
        case "pageDown": return move("pageDown")
        case "return": return main ? nil : "insertNewline:"
        case "delete": return word ? "deleteWordBackward:" : main ? "deleteToBeginningOfLine:" : "deleteBackward:"
        case "forwardDelete": return word ? "deleteWordForward:" : main ? "deleteToEndOfLine:" : "deleteForward:"
        default: return event.keyCode == 48 && modifiers.isDisjoint(with: [.shift, .control, .option, .command]) ? "insertTab:" : nil
        }
    }

    private static func shortcut(_ letter: String, shift: Bool) -> String? {
        switch letter {
        case "a": return "selectAll:"
        case "c": return "copy:"
        case "x": return "cut:"
        case "z": return shift ? "redo:" : "undo:"
        default: return nil
        }
    }
}
