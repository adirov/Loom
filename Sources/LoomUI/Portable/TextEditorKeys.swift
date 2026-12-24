import LoomCore

enum TextEditorKeys {
    #if os(macOS)
    static let platform = Platform.mac
    #elseif os(Windows)
    static let platform = Platform.windows
    #else
    static let platform = Platform.linux
    #endif

    enum Platform {
        case mac
        case linux
        case windows
    }

    static func command(for event: LoomInputEvent, on platform: Platform = platform) -> String? {
        let modifiers = event.eventModifiers, mac = platform == .mac
        let main = modifiers.contains(mac ? .command : .control)
        let word = modifiers.contains(.option) || main && !mac
        if main, mac || !modifiers.contains(.option), let letter = event.charactersIgnoringModifiers?.lowercased(), let command = shortcut(letter, shift: modifiers.contains(.shift)) { return command }
        func move(_ name: String) -> String { name + (modifiers.contains(.shift) ? "AndModifySelection:" : ":") }
        func paragraph(_ direction: String) -> String { platform == .windows ? "moveParagraph" + direction : "moveTo" + (direction == "Forward" ? "End" : "Beginning") + "OfDocument" }
        switch LoomKeyNames.navigation(event.keyCode) {
        case "left": return move(word ? "moveWordLeft" : main ? "moveToLeftEndOfLine" : "moveLeft")
        case "right": return move(word ? "moveWordRight" : main ? "moveToRightEndOfLine" : "moveRight")
        case "up": return move(main ? paragraph("Backward") : "moveUp")
        case "down": return move(main ? paragraph("Forward") : "moveDown")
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
