import CLoomBridge

enum LoomTextService {
    static func isAccepted(sends: Bool?, returns: Bool?, hasSelection: Bool, isEditable: Bool) -> Bool {
        loom_text_service(sends != nil, sends == true, returns != nil, returns == true, hasSelection, isEditable)
    }
}
