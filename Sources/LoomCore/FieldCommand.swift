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

    package static func keyName(_ name: String) -> String? {
        loom_field_key_name(name, name.utf8.count).map { String(cString: $0) }
    }
}
