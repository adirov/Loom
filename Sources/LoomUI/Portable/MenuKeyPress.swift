import CLoomBridge
import Foundation
import LoomCore

private extension LoomMenuNavigation.ReturnKey {
    init?(_ event: LoomInputEvent) {
        guard loom_menu_return(event.eventKind == .keyDown, event.keyCode) else { return nil }
        self.init(event.eventModifiers)
    }
}

extension LoomMenuNavigation {
    public static func returnKeyEquivalent(key: String, modifiers: LoomModifierFlags) -> String? {
        ReturnKey(modifiers).label(for: key)
    }

    static func returnKeyEquivalent(_ entries: [LoomMenuEntry], for event: LoomInputEvent) -> Int? {
        ReturnKey(event)?.match(in: entries)
    }

    public static func keyEquivalent(for event: LoomInputEvent) -> String? {
        let command = event.eventModifiers.intersection([.command, .shift, .option, .control]) == .command
        return shortcut((event.characters ?? "").lowercased(), code: event.keyCode, command: command)
    }

    public static func typed(_ event: LoomInputEvent) -> String {
        typed(event.characters ?? "")
    }
}

extension LoomMenuKeyPress {
    init(_ event: LoomInputEvent) {
        self.init(key: LoomKeyNames.navigation(event.keyCode), characters: event.characters ?? "", command: event.eventModifiers.contains(.command), isRepeat: event.isARepeat,
                  returnKey: LoomMenuNavigation.ReturnKey(event), shortcut: LoomMenuNavigation.keyEquivalent(for: event))
    }
}

extension LoomMenuEventPolicy.EventKind {
    init(_ event: LoomInputEvent) {
        switch event.eventKind {
        case .keyDown: self = .keyDown(event.keyCode)
        case .primaryDown: self = .leftMouseDown
        case .secondaryDown: self = .rightMouseDown
        case .otherDown: self = .otherMouseDown
        case .primaryUp: self = .leftMouseUp
        case .secondaryUp: self = .rightMouseUp
        case .moved: self = .mouseMoved
        case .entered: self = .mouseEntered
        case .exited: self = .mouseExited
        case .scroll: self = .scrollWheel
        default: self = .other
        }
    }
}
