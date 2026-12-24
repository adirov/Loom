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
        draggedRange = draggedRange.flatMap(follow)
        pendingDrag = pendingDrag.flatMap { pending in
            follow(pending.range).map { (pending.event, $0, pending.index + $0.location - pending.range.location) }
        }
    }

    func beginTextDrag(range: NSRange, event: LoomInputEvent) {
        guard viewport != nil else { return }
        draggedRange = range
        startDrag(exportedText(in: range), frame: accessibilityRect(for: range), event: event)
    }

    public func endDrag() {
        guard dropCaretIndex != nil else { return }
        dropCaretIndex = nil
        refreshSelection()
    }

    func dropAction(at point: CGPoint, offer: LoomTextDropOffer, fromSelf: Bool) -> LoomTextDropAction {
        let index = self.index(at: point)
        if fromSelf, LoomTextDrop.isInside(index, dragged: draggedRange) {
            endDrag()
            return .none
        }
        if dropCaretIndex != index {
            dropCaretIndex = index
            refreshSelection()
        }
        return LoomTextDrop.action(offer: offer, fromSelf: fromSelf)
    }

    func drop(_ action: LoomTextDropAction, at point: CGPoint, text: () -> NSAttributedString?) -> Bool {
        endDrag()
        guard action != .none else { return false }
        unmark()
        var index = self.index(at: point)
        let inserted: NSAttributedString
        let succeeded: Bool
        if let dragged = LoomTextDrop.movable(draggedRange, action: action, length: length) {
            inserted = lines.text.attributedSubstring(from: dragged)
            draggedRange = nil
            succeeded = editAsOneStep {
                guard edit(.other, replacing: dragged, with: NSAttributedString(string: ""), checks: true) else { return false }
                index = LoomTextDrop.index(index, afterRemoving: dragged)
                if edit(.other, replacing: NSRange(location: index, length: 0), with: inserted, checks: true) { return true }
                _ = edit(.other, replacing: NSRange(location: dragged.location, length: 0), with: inserted, checks: false)
                setSelection(dragged, user: false)
                return false
            }
        } else {
            guard let text = text() else { return false }
            inserted = text
            succeeded = edit(.other, replacing: NSRange(location: index, length: 0), with: text, checks: true)
        }
        guard succeeded else { return false }
        setSelection(NSRange(location: index, length: inserted.length), user: true)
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
