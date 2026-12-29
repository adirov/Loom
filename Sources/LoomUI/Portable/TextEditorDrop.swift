import CLoomBridge
import Foundation
import LoomCore
import LoomGeometry

extension LoomTextEditor {
    func finishTextDrag(movedAway: Bool) {
        defer { draggedRange = nil }
        guard let range = LoomTextDrop.removedAtTheEnd(draggedRange, movedAway: movedAway, length: length) else { return }
        _ = edit(.other, replacing: range, with: NSAttributedString(string: ""), checks: true)
    }

    func followDraggedText(editedRange: NSRange, changeInLength delta: Int) {
        func follow(_ dragged: NSRange) -> NSRange? {
            LoomTextDrop.range(dragged, afterEditing: editedRange, changeInLength: delta)
        }
        if let range = draggedRange {
            draggedRange = follow(range)
            if draggedRange == nil { endDrag() }
        }
        pendingDrag = pendingDrag.flatMap { pending in
            follow(pending.range).map { (pending.event, $0, pending.index + $0.location - pending.range.location) }
        }
    }

    func beginTextDrag(range: NSRange, event: LoomInputEvent) {
        guard viewport != nil else { return }
        draggedRange = range
        startDrag(range, event: event)
    }

    public func endDrag() {
        guard dropCaretIndex != nil else { return }
        dropCaretIndex = nil
        refreshSelection()
    }

    func dropAction(at point: CGPoint, offer: LoomTextDropOffer, fromSelf: Bool) -> LoomTextDropAction {
        let target = loom_drop_target(index(at: point), draggedRange?.location ?? -1, draggedRange?.length ?? 0, fromSelf)
        guard target >= 0 else { endDrag(); return .none }
        if dropCaretIndex != target {
            dropCaretIndex = target
            refreshSelection()
        }
        return LoomTextDrop.action(offer: offer, fromSelf: fromSelf)
    }

    func drop(_ action: LoomTextDropAction, at point: CGPoint, fromSelf: Bool, text: () -> NSAttributedString? = { nil }) -> Bool {
        endDrag()
        guard action != .none else { return false }
        unmark()
        let index = self.index(at: point), source = fromSelf ? draggedRange : nil
        guard !fromSelf || loom_drop_removed(source?.location ?? -1, source?.length ?? 0, true, length) else { return false }
        guard let inserted = source.map({ lines.text.attributedSubstring(from: $0) }) ?? text() else { return false }
        if fromSelf { draggedRange = nil }
        var step = loom_drop_begin(index, source?.location ?? -1, source?.length ?? 0, action == .move, length)
        func apply() -> Bool {
            while !step.finished {
                let range = NSRange(location: step.start, length: step.length)
                let value = step.erase ? NSAttributedString(string: "") : inserted
                step = loom_drop_reply(step, edit(.other, replacing: range, with: value, checks: !step.restore))
            }
            if step.restore, let source { setSelection(source, user: false) }
            return step.accepted
        }
        guard step.grouped ? editAsOneStep(apply) : apply() else { return false }
        setSelection(NSRange(location: step.destination, length: inserted.length), user: true)
        takeFocus()
        return true
    }

    private func attachmentRuns(in range: NSRange) -> [InlineAttachmentRun] {
        lines.attachments(in: range).map { InlineAttachmentRun(range: $0.range, text: $0.text) }
    }

    public func plainString(in range: NSRange) -> String {
        let clamped = clamp(range)
        return InlineAttachmentRun.plain(string, in: clamped, attachmentRuns(in: clamped))
    }

    func exportedText(in range: NSRange) -> NSAttributedString {
        let text = NSMutableAttributedString(attributedString: lines.text.attributedSubstring(from: range))
        InlineAttachmentRun.replacing(attachmentRuns(in: range), from: range.location) { range, string in
            var attributes = text.attributes(at: range.location, effectiveRange: nil)
            attributes.removeValue(forKey: .attachment)
            text.replaceExactly(in: range, with: NSAttributedString(string: string, attributes: attributes))
        }
        return text
    }
}
