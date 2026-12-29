import CLoomBridge

public enum LoomFieldCommand: Equatable {
    case cancel, deleteBackward, submit
    package init?(_ name: String) {
        switch name {
        case "cancelOperation:": self = .cancel
        case "deleteBackward:": self = .deleteBackward
        case "insertNewline:": self = .submit
        default: return nil
        }
    }

    private static let keys = Dictionary(uniqueKeysWithValues: (0..<loom_field_key_count()).map {
        (String(cString: loom_field_key_selector($0)), String(cString: loom_field_key_value($0)))
    })
    package static func keyName(_ name: String) -> String? { keys[name] }
}
