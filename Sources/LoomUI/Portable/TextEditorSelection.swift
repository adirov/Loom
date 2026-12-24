import Foundation
import LoomCore
import LoomGeometry

extension LoomTextEditor {
    public func select(_ range: NSRange) {
        unmark()
        setSelection(clamp(range), user: true)
    }

    public var caretIsUpstream: Bool { isUpstream(at: head) }

    func isUpstream(at index: Int) -> Bool {
        upstreamIndex == index && head == index && anchor == index
    }

    struct Movement {
        let vertical: Bool
        let target: (LoomTextEditor) -> Int
    }

    func movement(for name: String) -> Movement? {
        let base = name.replacingOccurrences(of: "AndModifySelection:", with: ":")
        switch base {
        case "moveLeft:":
            return Movement(vertical: false) { editor in editor.visualTarget(right: false, extending: name != base) }
        case "moveRight:":
            return Movement(vertical: false) { editor in editor.visualTarget(right: true, extending: name != base) }
        case "moveBackward:":
            return Movement(vertical: false) { editor in editor.horizontalTarget(forward: false, extending: name != base) }
        case "moveForward:":
            return Movement(vertical: false) { editor in editor.horizontalTarget(forward: true, extending: name != base) }
        case "moveUp:":
            return Movement(vertical: true) { editor in editor.verticalTarget(down: false, extending: name != base) }
        case "moveDown:":
            return Movement(vertical: true) { editor in editor.verticalTarget(down: true, extending: name != base) }
        case "moveWordLeft:", "moveWordRight:":
            let right = base == "moveWordRight:"
            return Movement(vertical: false) { editor in editor.wordTarget(forward: right != editor.isRightToLeftParagraph(at: editor.head)) }
        case "moveWordBackward:", "moveWordForward:":
            let forward = base == "moveWordForward:"
            return Movement(vertical: false) { editor in editor.wordTarget(forward: forward) }
        case "moveToBeginningOfLine:":
            return Movement(vertical: false) { editor in editor.lineRange(at: editor.head, upstream: editor.isUpstream(at: editor.head)).location }
        case "moveToEndOfLine:":
            return Movement(vertical: false) { editor in editor.lineEnd(at: editor.head) }
        case "moveToLeftEndOfLine:", "moveToRightEndOfLine:":
            let right = base == "moveToRightEndOfLine:"
            return Movement(vertical: false) { editor in
                if right != editor.isRightToLeftParagraph(at: editor.head) { return editor.lineEnd(at: editor.head) }
                return editor.lineRange(at: editor.head, upstream: editor.isUpstream(at: editor.head)).location
            }
        case "moveToBeginningOfParagraph:":
            return Movement(vertical: false) { editor in editor.paragraphRange(at: editor.head).location }
        case "moveToEndOfParagraph:":
            return Movement(vertical: false) { editor in editor.paragraphEnd(at: editor.head) }
        case "moveParagraphBackward:":
            return Movement(vertical: false) { editor in
                editor.paragraphRange(at: editor.horizontalTarget(forward: false, extending: true)).location
            }
        case "moveParagraphForward:":
            return Movement(vertical: false) { editor in
                let end = editor.paragraphEnd(at: editor.head)
                return end > editor.head ? end : editor.paragraphEnd(at: NSMaxRange(editor.paragraphRange(at: end)))
            }
        case "moveToBeginningOfDocument:", "pageUp:":
            return Movement(vertical: false) { _ in 0 }
        case "moveToEndOfDocument:", "pageDown:":
            return Movement(vertical: false) { editor in editor.length }
        default:
            return nil
        }
    }

    func horizontalTarget(forward: Bool, extending: Bool) -> Int {
        let range = selection
        if !extending, range.length > 0 { return forward ? NSMaxRange(range) : range.location }
        let text = characters
        if forward {
            return head >= text.length ? text.length : NSMaxRange(text.rangeOfComposedCharacterSequence(at: head))
        }
        return head == 0 ? 0 : text.rangeOfComposedCharacterSequence(at: head - 1).location
    }

    func visualTarget(right: Bool, extending: Bool) -> Int {
        let range = selection
        let rightToLeft = isRightToLeftParagraph(at: head)
        if !extending, range.length > 0 { return LoomWritingDirection.edge(of: range, right: right, rightToLeft: rightToLeft) }
        guard let line = bidiLine(at: head, upstream: isUpstream(at: head)), line.holdsCaret(at: head) else {
            return horizontalTarget(forward: right != rightToLeft, extending: true)
        }
        let target = line.target(from: head, right: right, text: characters)
        if target.upstream { pendingUpstream = true }
        return target.index
    }

    func wordTarget(forward: Bool) -> Int {
        if forward { return head >= length ? length : lines.nextWord(from: head, forward: true) }
        return head == 0 ? 0 : lines.nextWord(from: head, forward: false)
    }

    func verticalTarget(down: Bool, extending: Bool) -> Int {
        let range = selection
        let origin = extending || range.length == 0 ? head : (down ? NSMaxRange(range) : range.location)
        let caret = caretRectInContainer(at: origin, upstream: isUpstream(at: origin))
        let x = goalX ?? caret.minX
        goalX = x
        let y = down ? caret.maxY + 1 : caret.minY - 1
        if y < 0 { return 0 }
        if y > lines.used.maxY { return length }
        let index = indexInContainer(at: CGPoint(x: x, y: y))
        pendingUpstream = isSoftLineStart(index) && y < caretRectInContainer(at: index).minY
        return index
    }

    func move(_ target: Int, extending: Bool, vertical: Bool) {
        let goal = goalX
        moveHead(to: target, extending: extending)
        if vertical { goalX = goal }
    }

    func moveHead(to index: Int, extending: Bool) {
        let clamped = min(max(0, index), length)
        upstreamIndex = pendingUpstream && !extending ? clamped : nil
        pendingUpstream = false
        let current = selection
        if extending {
            head = clamped
        } else {
            anchor = clamped
            head = clamped
        }
        applySelectionFilter(from: current)
        goalX = nil
        closeUndoGroup()
        updateTypingAttributes()
        selectionDidChange()
    }

    func setSelection(_ range: NSRange, user: Bool) {
        upstreamIndex = nil
        pendingUpstream = false
        let current = selection
        anchor = range.location
        head = NSMaxRange(range)
        if user { applySelectionFilter(from: current) }
        goalX = nil
        if user {
            closeUndoGroup()
            updateTypingAttributes()
        }
        selectionDidChange()
    }

    func applySelectionFilter(from current: NSRange) {
        guard let selectionFilter, composition == nil else { return }
        let proposed = selection
        let filtered = clamp(selectionFilter(proposed, current))
        guard filtered != proposed else { return }
        if head >= anchor {
            anchor = filtered.location
            head = NSMaxRange(filtered)
        } else {
            anchor = NSMaxRange(filtered)
            head = filtered.location
        }
    }

    func endsWithNewline() -> Bool {
        length > 0 && characters.character(at: length - 1) == 10
    }

    func isSoftLineStart(_ index: Int) -> Bool {
        guard index > 0, index < length, characters.character(at: index - 1) != 10 else { return false }
        return lineRange(at: index).location == index
    }

    func lineRange(at index: Int, upstream: Bool = false) -> NSRange {
        line(at: index, upstream: upstream)?.range ?? NSRange(location: length, length: 0)
    }

    private func line(at index: Int, upstream: Bool) -> TextEditorLine? {
        if length == 0 || (index >= length && endsWithNewline()) { return nil }
        return lines.line(at: upstream && isSoftLineStart(index) ? index - 1 : min(index, length - 1))
    }

    func lineEnd(at index: Int) -> Int {
        let line = lineRange(at: index, upstream: isUpstream(at: index))
        let text = characters
        var end = NSMaxRange(line)
        if end > line.location, end <= text.length, text.character(at: end - 1) == 10 {
            end -= 1
        } else if end < text.length {
            pendingUpstream = true
        }
        return end
    }

    func paragraphRange(at index: Int) -> NSRange {
        let text = characters
        guard text.length > 0 else { return NSRange(location: 0, length: 0) }
        return text.paragraphRange(for: NSRange(location: min(index, text.length), length: 0))
    }

    func paragraphEnd(at index: Int) -> Int {
        let text = characters
        let location = min(index, text.length)
        var end = 0
        text.getParagraphStart(nil, end: nil, contentsEnd: &end, for: NSRange(location: location, length: 0))
        return max(end, location)
    }

    func wordRange(at index: Int) -> NSRange {
        guard length > 0 else { return NSRange(location: 0, length: 0) }
        return lines.word(at: min(index, length - 1))
    }

    func isRightToLeftParagraph(at index: Int) -> Bool {
        lines.isRightToLeft(at: min(index, length))
    }

    func bidiLine(at index: Int, upstream: Bool) -> LoomBidiLine? {
        line(at: index, upstream: upstream).flatMap(bidiLine)
    }

    private func bidiLine(in line: TextEditorLine) -> LoomBidiLine? {
        var range = line.range
        if range.length > 0, characters.character(at: NSMaxRange(range) - 1) == 10 { range.length -= 1 }
        return lines.bidiLine(range, in: line)
    }

    public func caretRect(at index: Int) -> CGRect {
        caretRectInContainer(at: index, upstream: isUpstream(at: index)).offsetBy(dx: textInset.width, dy: textOriginY)
    }

    func caretRectInContainer(at proposed: Int, upstream: Bool = false) -> CGRect {
        let length = self.length
        let index = min(max(0, proposed), length)
        if upstream, isSoftLineStart(index) {
            let line = lines.line(at: index - 1).rect
            return CGRect(x: min(lines.trailingX(at: index - 1), line.maxX - caretWidth), y: line.minY, width: caretWidth, height: line.height)
        }
        if index == length, length == 0 || endsWithNewline() {
            return CGRect(x: lines.emptyLine(typingAttributes).caretX(caretWidth: caretWidth), y: length == 0 ? 0 : lines.lastEmptyLine.minY,
                          width: caretWidth, height: lines.lineHeight(typingAttributes))
        }
        let whole = lines.line(at: index < length ? index : index - 1), line = whole.rect
        let x: CGFloat
        if let bidi = bidiLine(in: whole), bidi.holdsCaret(at: index) {
            x = bidi.caret(index)
        } else if index < length {
            x = line.minX + lines.glyphOrigin(at: index).x
        } else {
            x = lines.trailingX(at: index - 1)
        }
        return CGRect(x: x, y: line.minY, width: caretWidth, height: line.height)
    }

    public func index(at point: CGPoint) -> Int {
        indexInContainer(at: inContainer(point))
    }

    private func inContainer(_ point: CGPoint) -> CGPoint {
        CGPoint(x: point.x - textInset.width, y: point.y - textOriginY)
    }

    func indexInContainer(at point: CGPoint) -> Int {
        guard length > 0 else { return 0 }
        if point.y < 0 { return 0 }
        if point.y >= lines.used.maxY { return length }
        let empty = lines.lastEmptyLine
        if !empty.isEmpty, point.y >= empty.minY { return length }
        let hit = lines.hit(point)
        guard hit.character < length else { return length }
        let text = characters
        if text.character(at: hit.character) == 10 { return hit.character }
        if let bidi = bidiIndex(at: point, character: hit.character) { return bidi }
        let composed = text.rangeOfComposedCharacterSequence(at: hit.character)
        return hit.fraction > 0.5 ? NSMaxRange(composed) : composed.location
    }

    private func bidiIndex(at point: CGPoint, character: Int) -> Int? {
        guard let line = bidiLine(at: character, upstream: false) else { return nil }
        let used = lines.line(at: line.range.location).used
        return line.index(at: point.x, from: used.minX, to: used.maxX, text: characters, frame: lines.frame)
    }

    func characterIndex(at point: CGPoint) -> Int {
        let index = self.index(at: point)
        guard index > 0, index < length else { return index }
        return lines.hit(inContainer(point)).character
    }

    func hitIsUpstream(_ point: CGPoint, _ index: Int) -> Bool {
        isSoftLineStart(index) && point.y - textOriginY < caretRectInContainer(at: index).minY
    }

    public func rect(for proposedRange: NSRange) -> (rect: CGRect, range: NSRange)? {
        guard proposedRange.location != NSNotFound else { return nil }
        let range = clamp(proposedRange)
        if range.length == 0 {
            return (caretRect(at: range.location), range)
        }
        guard let first = lines.segments(of: NSIntersectionRange(lines.line(at: range.location).range, range)).first else {
            return (caretRect(at: range.location), NSRange(location: range.location, length: 0))
        }
        return (first.box.offsetBy(dx: textInset.width, dy: textOriginY), NSIntersectionRange(first.range, range))
    }

    func accessibilityLines() -> [NSRange] {
        var ranges: [NSRange] = [], next = 0
        while next < length {
            let line = lines.line(at: next).range
            guard NSMaxRange(line) > next else { break }
            ranges.append(line)
            next = NSMaxRange(line)
        }
        if ranges.isEmpty || characters.character(at: length - 1) == 10 {
            ranges.append(NSRange(location: length, length: 0))
        }
        return ranges
    }

    public func accessibilityRange(at point: CGPoint) -> NSRange {
        guard length > 0 else { return NSRange(location: 0, length: 0) }
        return characters.rangeOfComposedCharacterSequence(at: min(index(at: point), length - 1))
    }

    public func accessibilityRect(for range: NSRange) -> CGRect {
        let clamped = clamp(range)
        if clamped.length == 0 { return caretRect(at: clamped.location) }
        let union = lines.segments(of: clamped).reduce(CGRect.null) { $0.union($1.box) }
        return union.isNull ? caretRect(at: clamped.location) : union.offsetBy(dx: textInset.width, dy: textOriginY)
    }

    func selectionRects() -> [CGRect] {
        let range = selection
        guard range.length > 0 else { return [] }
        let text = characters
        var paragraphEnd = 0
        var rightToLeft = false
        var rects = lines.segments(of: range).map { segment -> CGRect in
            let (bounds, line) = (segment.bounds, segment.line)
            if segment.continues, segment.range.location >= paragraphEnd {
                paragraphEnd = NSMaxRange(text.paragraphRange(for: NSRange(location: segment.range.location, length: 0)))
                rightToLeft = isRightToLeftParagraph(at: segment.range.location)
            }
            let minX = segment.continues && rightToLeft ? min(bounds.minX, line.minX) : bounds.minX
            let maxX = segment.continues && !rightToLeft ? line.maxX : bounds.maxX
            return CGRect(x: minX + textInset.width, y: line.minY + textOriginY, width: max(0, maxX - minX), height: line.height)
        }
        if endsWithNewline(), NSMaxRange(range) == length {
            let empty = lines.lastEmptyLine
            if !empty.isEmpty { rects.append(CGRect(x: empty.minX + textInset.width, y: empty.minY + textOriginY, width: caretWidth, height: empty.height)) }
        }
        return rects
    }

    func pointInSelection(_ point: CGPoint) -> Bool {
        selection.length > 0 && selectionRects().contains { $0.contains(point) }
    }
}
