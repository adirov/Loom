import CLoomBridge
import Foundation

protocol TextEditorHistory: AnyObject {
    var closesPendingGroup: (() -> Void)? { get set }
    var hasPendingGroup: (() -> Bool)? { get set }
    var allowsChanges: (() -> Bool)? { get set }
    var didApply: (() -> Void)? { get set }
    var canUndo: Bool { get }
    var canRedo: Bool { get }
    var groupingLevel: Int { get }
    func beginUndoGrouping()
    func endUndoGrouping()
    func undo()
    func redo()
    func register(for editor: LoomTextEditor, _ action: @escaping (LoomTextEditor) -> Void)
    func removeAllActions()
    func removeActions(of editor: LoomTextEditor)
}

final class TextEditorUndoStack: TextEditorHistory {
    static let limit = loom_history_limit()

    var closesPendingGroup: (() -> Void)?
    var hasPendingGroup: (() -> Bool)?
    var allowsChanges: (() -> Bool)?
    var didApply: (() -> Void)?

    private let id = loom_history_new()
    private var state = LoomHistoryState()
    private var actions: [UInt64: () -> Void] = [:]
    private var next: UInt64 = 0

    deinit { _ = loom_bridge_free(id) }

    var groupingLevel: Int { state.level }
    var isApplying: Bool { state.applying }
    var canUndo: Bool { allowsChanges?() != false && (hasPendingGroup?() == true || state.undo) }
    var canRedo: Bool { allowsChanges?() != false && state.redo }

    func beginUndoGrouping() { update(loom_history_group(id, true)) }
    func endUndoGrouping() { update(loom_history_group(id, false)) }
    func removeAllActions() { update(loom_history_remove(id, 0)) }
    func removeActions(of editor: LoomTextEditor) { update(loom_history_remove(id, editor.historyOwner)) }

    func register(for editor: LoomTextEditor, _ action: @escaping (LoomTextEditor) -> Void) {
        add(editor.historyOwner) { [weak editor] in if let editor { action(editor) } }
    }

    func register(_ action: @escaping () -> Void) { add(0, action) }

    private func add(_ owner: UInt64, _ action: @escaping () -> Void) {
        next += 1
        actions[next] = action
        update(loom_history_add(id, owner, next))
    }

    private func update(_ result: LoomHistoryState) {
        state = result
        var discarded = result.discarded
        while discarded != 0 {
            actions.removeValue(forKey: discarded)
            discarded = loom_history_discarded(id)
        }
    }

    func undo() { apply(undo: true) }
    func redo() { apply(undo: false) }

    private func apply(undo: Bool) {
        guard allowsChanges?() != false, !isApplying else { return }
        closesPendingGroup?()
        var step = loom_history_start(id, undo)
        update(step)
        while step.action != 0 {
            actions.removeValue(forKey: step.action)?()
            step = loom_history_next(id)
            update(step)
        }
        didApply?()
    }
}
