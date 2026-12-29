import CLoomBridge
import LoomCore

enum TextEditorKeys {
    static func command(for event: LoomInputEvent, on platform: LoomSystem = .current) -> String? {
        let modifiers = event.eventModifiers
        let text = modifiers.contains(.command) ? event.charactersIgnoringModifiers?.utf8 : nil
        let letter = text?.count == 1 ? text?.first ?? 0 : 0
        return loom_editor_command(platform == .mac, platform == .windows, event.keyCode, letter, UInt32(truncatingIfNeeded: modifiers.rawValue))
            .map { String(cString: $0) }
    }
}
