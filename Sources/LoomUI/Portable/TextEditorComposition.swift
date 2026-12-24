import Foundation
import LoomCore

extension LoomTextEditor {
    public func mark(_ text: String, selecting selectedRange: NSRange, replacing replacementRange: NSRange) {
        guard isEditable, allowsInputChanges?() != false else { return }
        let range: NSRange
        if replacementRange.location != NSNotFound {
            range = clamp(replacementRange)
        } else {
            range = markedRange.location != NSNotFound ? markedRange : selection
        }
        if text.isEmpty {
            if composition != nil {
                cancelComposition()
            } else if range.length > 0 {
                _ = edit(.other, replacing: range, with: NSAttributedString(string: ""), checks: true)
            }
            return
        }
        if composition == nil {
            closeUndoGroup()
            composition = Composition(text: attributedText, selection: selection, attributes: typingAttributes)
        } else if range != markedRange {
            composition?.singleRange = false
        }
        let marked = NSAttributedString(string: text, attributes: composition?.attributes ?? typingAttributes)
        mutateText { lines.replace(range, with: marked) }
        markedRange = NSRange(location: range.location, length: marked.length)
        let location = selectedRange.location == NSNotFound ? marked.length : min(max(0, selectedRange.location), marked.length)
        let length = min(max(0, selectedRange.length), marked.length - location)
        anchor = markedRange.location + location
        head = anchor + length
        applyMarkedPresentation(clause: NSRange(location: anchor, length: length))
        textDidChange()
        selectionDidChange()
    }

    public func unmark() {
        _ = commitMarkedText(forDeletion: false)
    }

    func commitMarkedText(forDeletion: Bool) -> Bool {
        guard composition != nil else { return true }
        let before = editState
        guard allowsInputChanges?() != false else { return false }
        if forDeletion, !isEditable || editState != before { return false }
        let accepted = finishComposition(committed: markedRange, forDeletion: forDeletion)
        guard composition == nil else { return false }
        discardInputMethodText()
        return accepted && (!forDeletion || isEditable)
    }

    func discardReplacedComposition() {
        guard compositionWasReplaced else { return }
        compositionWasReplaced = false
        guard composition == nil else { return }
        lines.clearUnderlines()
        discardInputMethodText()
    }

    func finishComposition(committed: NSRange?, forDeletion: Bool = false) -> Bool {
        guard let original = composition else { return false }
        composition = nil
        markedRange = NSRange(location: NSNotFound, length: 0)
        lines.clearUnderlines()
        let final = characters
        let initial = original.text.string as NSString
        var prefix = 0
        let shortest = min(final.length, initial.length)
        let mark = original.singleRange ? committed : nil
        let prefixLimit = min(shortest, mark?.location ?? shortest)
        while prefix < prefixLimit, final.character(at: prefix) == initial.character(at: prefix) { prefix += 1 }
        var suffix = 0
        let suffixLimit = min(shortest - prefix, mark.map { final.length - NSMaxRange($0) } ?? shortest)
        while suffix < suffixLimit, final.character(at: final.length - 1 - suffix) == initial.character(at: initial.length - 1 - suffix) { suffix += 1 }
        let changed = NSRange(location: prefix, length: final.length - prefix - suffix)
        let replaced = original.text.attributedSubstring(from: NSRange(location: prefix, length: initial.length - prefix - suffix))
        let replacement = lines.text.attributedSubstring(from: changed)
        let hasChanges = !replaced.isEqual(to: replacement)
        if hasChanges, let shouldChangeText {
            let removed = NSRange(location: prefix, length: replaced.length)
            let composed = (anchor, head)
            mutateText { lines.replace(changed, with: replaced) }
            anchor = original.selection.location
            head = NSMaxRange(original.selection)
            let before = editState
            let accepted = shouldChangeText(removed, replacement)
            if forDeletion, composition != nil { return false }
            let hostEdited = forDeletion && characterRevision != before.revision
            guard accepted, !hostEdited, !forDeletion || selection == before.selection else {
                if mark == nil && !hostEdited { mutateText { lines.setText(original.text) } }
                textDidChange()
                selectionDidChange()
                return false
            }
            mutateText { lines.replace(removed, with: replacement) }
            (anchor, head) = composed
        }
        let committedState = editState
        if hasChanges {
            closeUndoGroup()
            history.beginUndoGrouping()
            registerUndo(range: changed, text: replaced, selection: original.selection)
            history.endUndoGrouping()
        }
        textDidChange()
        selectionDidChange()
        return editState == committedState
    }

    func cancelComposition() {
        guard let original = composition else { return }
        composition = nil
        markedRange = NSRange(location: NSNotFound, length: 0)
        lines.clearUnderlines()
        mutateText { lines.setText(original.text) }
        anchor = original.selection.location
        head = NSMaxRange(original.selection)
        textDidChange()
        selectionDidChange()
    }

    func applyMarkedPresentation(clause: NSRange) {
        lines.clearUnderlines()
        guard markedRange.location != NSNotFound, markedRange.length > 0 else { return }
        lines.underline(markedRange, .marked)
        if clause.length > 0 { lines.underline(clause, .clause) }
    }

    func processEdit(range: NSRange, delta: Int, characters charactersChanged: Bool, attributes: Bool, report: () -> Void = {}) {
        if charactersChanged {
            characterRevision += 1
            followDraggedText(editedRange: range, changeInLength: delta)
        }
        if ownedStorageEdits == 0 { followExternalEdit(range: range, delta: delta, charactersChanged: charactersChanged) }
        if charactersChanged || attributes { alignParagraphs(around: range) }
        report()
        guard charactersChanged else { return }
        textChecking.recordEdit(range: range, delta: delta, textLength: length)
    }

    func followExternalEdit(range: NSRange, delta: Int, charactersChanged: Bool) {
        if charactersChanged {
            closeUndoGroup()
            history.removeActions(of: self)
            let replacedEnd = NSMaxRange(range) - delta
            let length = self.length
            func follow(_ index: Int) -> Int {
                let moved = index >= replacedEnd ? index + delta : (index > range.location ? NSMaxRange(range) : index)
                return min(max(0, moved), length)
            }
            let previous = selection
            let replaced = NSRange(location: range.location, length: replacedEnd - range.location)
            let overlaps = NSIntersectionRange(previous, replaced).length > 0 || (previous.location > replaced.location && previous.location < replacedEnd)
            if overlaps {
                anchor = min(NSMaxRange(range), length)
                head = anchor
            } else {
                anchor = follow(anchor)
                head = follow(head)
            }
            lastEditLocation = lastEditLocation.map(follow)
            let insideMarked = NSIntersectionRange(markedRange, replaced).length > 0 || (replaced.location > markedRange.location && replaced.location < NSMaxRange(markedRange))
            if composition != nil, insideMarked {
                composition = nil
                markedRange = NSRange(location: NSNotFound, length: 0)
                compositionWasReplaced = true
            } else if var original = composition {
                let text = NSMutableAttributedString(attributedString: original.text)
                let precedes = replacedEnd <= markedRange.location
                let location = precedes ? range.location : range.location + text.length - (length - delta)
                let start = min(max(0, location), text.length)
                text.replaceExactly(in: NSRange(location: start, length: min(replaced.length, text.length - start)), with: lines.text.attributedSubstring(from: range))
                if original.selection.location > start || (precedes && original.selection.location == start) {
                    original.selection.location = max(start, original.selection.location + delta)
                }
                original.selection.length = min(original.selection.length, text.length - original.selection.location)
                if precedes { markedRange.location += delta }
                original.text = text
                composition = original
            }
            if let drop = dropCaretIndex { dropCaretIndex = follow(drop) }
            upstreamIndex = nil
            pendingUpstream = false
            goalX = nil
        }
        paintIsCurrent = false
        needsFullRedraw = true
        guard !externalRefreshPending else { return }
        externalRefreshPending = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.externalRefreshPending = false
            self.discardReplacedComposition()
            self.reportAttachmentFrames()
            self.reportContentSize()
            self.refresh()
        }
    }

    func alignParagraphs(around range: NSRange) {
        guard alignsParagraphsByWritingDirection else { return }
        mutateText { lines.alignParagraphs(around: range, interfaceRightToLeft: interfaceRightToLeft) }
    }

    func applyInterfaceAlignment() {
        guard alignsParagraphsByWritingDirection else { return }
        typingAttributes = lines.aligned(typingAttributes, toRight: interfaceRightToLeft)
        defaultAttributes = lines.aligned(defaultAttributes, toRight: interfaceRightToLeft)
        alignParagraphs(around: NSRange(location: 0, length: length))
        refresh()
    }
}
