import CLoomBridge
import LoomCore

extension LoomSearchEditorEvent {
    func answer(_ model: LoomSearchFieldModel, responder: Bool, policy: LoomRule?) -> LoomSearchEditorAction? {
        if let policy { return route(to: policy, model: model, responder: responder) }
        let event = Array(rawValue.utf8)
        switch loom_search_action(model.flags, event, event.count, responder) {
        case 1: return .change(.focus, animated: true)
        case 2: return .refocus
        case 3: return .clear
        case 4: return .change(.none, animated: true)
        case 5: return .change(.none, animated: false)
        default: return nil
        }
    }
}
