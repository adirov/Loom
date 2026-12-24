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
    private struct Action {
        weak var editor: LoomTextEditor?
        let run: (LoomTextEditor) -> Void
    }

    private enum Phase {
        case editing
        case undoing
        case redoing
    }

    static let limit = 100

    var closesPendingGroup: (() -> Void)?
    var hasPendingGroup: (() -> Bool)?
    var allowsChanges: (() -> Bool)?
    var didApply: (() -> Void)?
    private(set) var groupingLevel = 0
    private var phase = Phase.editing
    private var open: [Action] = []
    private var undone: [[Action]] = []
    private var redone: [[Action]] = []

    var canUndo: Bool { allowsChanges?() != false && (hasPendingGroup?() == true || !undone.isEmpty) }
    var canRedo: Bool { allowsChanges?() != false && !redone.isEmpty }

    func beginUndoGrouping() { groupingLevel += 1 }

    func endUndoGrouping() {
        guard groupingLevel > 0 else { return }
        groupingLevel -= 1
        if groupingLevel == 0 { closeStep() }
    }

    func register(for editor: LoomTextEditor, _ action: @escaping (LoomTextEditor) -> Void) {
        open.append(Action(editor: editor, run: action))
        if phase == .editing { redone.removeAll() }
        if groupingLevel == 0 { closeStep() }
    }

    func removeAllActions() {
        open.removeAll()
        undone.removeAll()
        redone.removeAll()
    }

    func removeActions(of editor: LoomTextEditor) {
        func others(_ step: [Action]) -> [Action] { step.filter { $0.editor !== editor } }
        open = others(open)
        undone = undone.map(others).filter { !$0.isEmpty }
        redone = redone.map(others).filter { !$0.isEmpty }
    }

    func undo() { apply(.undoing) { undone.popLast() } }
    func redo() { apply(.redoing) { redone.popLast() } }

    private func apply(_ next: Phase, _ step: () -> [Action]?) {
        guard allowsChanges?() != false, phase == .editing else { return }
        closesPendingGroup?()
        phase = next
        beginUndoGrouping()
        for action in (step() ?? []).reversed() {
            if let editor = action.editor { action.run(editor) }
        }
        endUndoGrouping()
        phase = .editing
        didApply?()
    }

    private func closeStep() {
        guard !open.isEmpty else { return }
        if phase == .undoing { redone.append(open) } else { undone.append(open) }
        open = []
        if undone.count > Self.limit { undone.removeFirst() }
    }
}
