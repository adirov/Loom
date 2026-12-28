import Foundation
import LoomCore
import LoomGeometry

extension LoomTextEditor {
    public func select(_ range: NSRange) {
        unmark()
        setSelection(clamp(range), user: true)
    }

    public var caretIsUpstream: Bool { isUpstream(at: head) && isSoftLineStart(head) }

    func isUpstream(at index: Int) -> Bool {
        upstreamIndex == index && head == index
    }

    struct Movement {
        let vertical: Bool
        let target: (LoomTextEditor) -> Int
    }

    func movement(for name: String) -> Movement? {
        let base = name.replacingOccurrences(of: "AndModifySelection:", with: ":")
        switch base {
        case "moveLeft:", "moveRight:":
            return Movement(vertical: false) { $0.visualTarget(right: base == "moveRight:", extending: name != base) }
        case "moveBackward:", "moveForward:":
            return Movement(vertical: false) { $0.horizontalTarget(forward: base == "moveForward:", extending: name != base) }
        case "moveUp:", "pageUp:", "moveDown:", "pageDown:":
            return Movement(vertical: true) { $0.verticalTarget(down: base.hasSuffix("Down:"), page: base.hasPrefix("page"), extending: name != base) }
        case "moveWordLeft:", "moveWordRight:":
            let right = base == "moveWordRight:"
            return Movement(vertical: false) { editor in editor.wordTarget(forward: right != editor.isRightToLeftParagraph(at: editor.head)) }
        case "moveWordBackward:", "moveWordForward:":
            return Movement(vertical: false) { editor in editor.wordTarget(forward: base == "moveWordForward:") }
        case "moveToBeginningOfLine:", "moveToEndOfLine:":
            return Movement(vertical: false) { editor in editor.lineTarget(end: base == "moveToEndOfLine:") }
        case "moveToLeftEndOfLine:", "moveToRightEndOfLine:":
            let right = base == "moveToRightEndOfLine:"
            return Movement(vertical: false) { editor in editor.lineTarget(end: right != editor.isRightToLeftParagraph(at: editor.head)) }
        case "moveToBeginningOfParagraph:":
            return Movement(vertical: false) { editor in editor.paragraphRange(at: editor.head).location }
        case "moveToEndOfParagraph:":
            return Movement(vertical: false) { editor in editor.paragraphEnd(at: editor.head) }
        case "moveParagraphBackward:", "moveToNextParagraph:":
            return Movement(vertical: false) { LoomFieldCaret.paragraphStep(in: $0.characters, from: $0.head, forward: base == "moveToNextParagraph:") }
        case "moveParagraphForward:":
            return Movement(vertical: false) { editor in
                let end = editor.paragraphEnd(at: editor.head)
                return end > editor.head ? end : editor.paragraphEnd(at: NSMaxRange(editor.paragraphRange(at: end)))
            }
        case "moveToBeginningOfDocument:", "moveToEndOfDocument:":
            return Movement(vertical: false) { base == "moveToEndOfDocument:" ? $0.length : 0 }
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
        let upstream = isUpstream(at: head), text = characters, current = line(at: head, upstream: upstream), bidi = current.flatMap(bidiLine).flatMap { $0.holdsCaret(at: head) ? $0 : nil }
        var target = bidi?.target(from: head, upstream: upstream, right: right, text: text) ?? (index: horizontalTarget(forward: right != rightToLeft, extending: true), upstream: false)
        if let landed = line(at: target.index, upstream: target.upstream), landed.range != current?.range {
            if let other = bidiLine(in: landed) {
                let inward = (right != rightToLeft) != other.rightToLeftBase
                target = other.step(from: inward ? -.infinity : .infinity, right: inward, text: text) ?? target
            } else if target.upstream {
                target = (text.rangeOfComposedCharacterSequence(at: target.index - 1).location, false)
            }
        }
        pendingUpstream = target.upstream
        return target.index
    }

    func wordTarget(forward: Bool) -> Int {
        head == (forward ? length : 0) ? head : lines.nextWord(from: head, forward: forward)
    }

    private func lineTarget(end: Bool) -> Int {
        guard let range = line(at: head, upstream: caretIsUpstream)?.range else { return length }
        guard end else { return range.location }
        let limit = NSMaxRange(range)
        let trailing = min(range.length, breakLength(before: limit))
        pendingUpstream = trailing == 0 && limit < length
        return limit - trailing
    }

    func verticalTarget(down: Bool, page: Bool, extending: Bool) -> Int {
        let range = selection
        let origin = extending || range.length == 0 ? head : (down ? NSMaxRange(range) : range.location)
        let caret = caretRectInContainer(at: origin, upstream: isUpstream(at: origin))
        let next = down ? caret.maxY + 1 : caret.minY - 1
        var point = CGPoint(x: verticalGoal?.x ?? caret.minX, y: next)
        if page, next >= 0, next < lines.used.maxY {
            let height = lines.lineHeight(defaultAttributes)
            let visible = view.map { $0.bounds.intersection($0.visibleRect).height } ?? viewport?.height ?? 0
            let rows = LoomTextEdit.linesPerPage(height: Double(visible), lineHeight: Double(height))
            let distance = CGFloat(rows) * height
            let start = verticalGoal.flatMap { (caret.minY..<caret.maxY).contains($0.y) ? $0.y : nil } ?? caret.midY
            point.y = down ? min(lines.used.maxY - 1, max(next, start + distance)) : max(0, min(next, start - distance))
        }
        verticalGoal = point
        let index = indexInContainer(at: point)
        pendingUpstream = isSoftLineStart(index) && point.y < caretRectInContainer(at: index).minY
        return index
    }

    func move(_ target: Int, extending: Bool, vertical: Bool) {
        let goal = verticalGoal
        moveHead(to: target, extending: extending)
        if vertical { verticalGoal = goal }
    }

    func moveHead(to index: Int, extending: Bool) {
        let clamped = min(max(0, index), length)
        upstreamIndex = pendingUpstream ? clamped : nil
        pendingUpstream = false
        let current = selection
        if !extending { anchor = clamped }
        head = clamped
        finishSelection(from: current, user: true)
    }

    func setSelection(_ range: NSRange, user: Bool) {
        upstreamIndex = nil
        pendingUpstream = false
        let current = selection
        anchor = range.location
        head = NSMaxRange(range)
        finishSelection(from: current, user: user)
    }

    private func finishSelection(from current: NSRange, user: Bool) {
        if user { applySelectionFilter(from: current) }
        verticalGoal = nil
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
        let reversed = head < anchor
        anchor = reversed ? NSMaxRange(filtered) : filtered.location
        head = reversed ? filtered.location : NSMaxRange(filtered)
    }

    private func breakLength(before end: Int) -> Int {
        let text = characters
        guard end > 0, end <= text.length, let last = Unicode.Scalar(text.character(at: end - 1)), TextEditorTypesetParagraph.lineBreaks.contains(last) else { return 0 }
        return last == "\n" && end > 1 && text.character(at: end - 2) == 13 ? 2 : 1
    }

    func isSoftLineStart(_ index: Int) -> Bool {
        guard index > 0, index < length, breakLength(before: index) == 0 else { return false }
        return lines.line(at: index).range.location == index
    }

    private func line(at index: Int, upstream: Bool) -> TextEditorLine? {
        if length == 0 || (index >= length && breakLength(before: length) > 0) { return nil }
        return lines.line(at: upstream && isSoftLineStart(index) ? index - 1 : min(index, length - 1))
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
        range.length -= min(range.length, breakLength(before: NSMaxRange(range)))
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
        if index == length, length == 0 || breakLength(before: length) > 0 {
            let line = lines.lastEmptyLine
            var empty = lines.emptyLine(typingAttributes)
            if line.width > 0 { empty.width = line.width }
            return CGRect(x: line.minX + empty.caretX(caretWidth: caretWidth), y: length == 0 ? 0 : line.minY,
                          width: caretWidth, height: lines.lineHeight(typingAttributes))
        }
        let whole = lines.line(at: index < length ? index : index - 1), line = whole.rect
        let x: CGFloat
        if let bidi = bidiLine(in: whole), bidi.holdsCaret(at: index) {
            x = upstream ? bidi.caret(index).secondary : bidi.caret(index).primary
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
        let at = inContainer(point), caret = caretRectInContainer(at: index), other = caretRectInContainer(at: index, upstream: true)
        return isSoftLineStart(index) ? at.y < caret.minY : abs(at.x - other.minX) < abs(at.x - caret.minX)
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
        if ranges.isEmpty || breakLength(before: length) > 0 {
            ranges.append(NSRange(location: length, length: 0))
        }
        return ranges
    }

    func rightToLeftRanges(in lines: [NSRange]) -> [NSRange] {
        guard string.unicodeScalars.contains(where: LoomTextDirection.belongsToRightToLeftScript) else { return [] }
        return lines.flatMap { $0.length == 0 ? [] : bidiLine(at: $0.location, upstream: false)?.rightToLeftRuns ?? [] }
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
        let mixes = text.substring(with: text.paragraphRange(for: range)).unicodeScalars.contains(where: LoomTextDirection.belongsToRightToLeftScript)
        var rects = lines.segments(of: range).flatMap { segment -> [CGRect] in
            let line = segment.line
            if segment.continues, segment.range.location >= paragraphEnd {
                paragraphEnd = NSMaxRange(text.paragraphRange(for: NSRange(location: segment.range.location, length: 0)))
                rightToLeft = isRightToLeftParagraph(at: segment.range.location)
            }
            let boxes = mixes ? lines.boxes(of: segment.range) : nil
            var parts = boxes ?? [segment.bounds]
            if segment.continues {
                let content = boxes == nil ? segment.bounds : lines.frame(of: lines.line(at: segment.range.location).range) ?? segment.bounds
                let start = rightToLeft ? line.minX : content.maxX, end = rightToLeft ? content.minX : line.maxX
                parts.append(CGRect(x: start, y: content.minY, width: max(0, end - start), height: content.height))
            }
            let limit = segment.continues && !rightToLeft ? line.maxX : .greatestFiniteMagnitude
            return joined(parts).map { CGRect(x: $0.minX + textInset.width, y: line.minY + textOriginY, width: max(0, min($0.maxX, limit) - $0.minX), height: line.height) }
        }
        if breakLength(before: length) > 0, NSMaxRange(range) == length {
            let empty = lines.lastEmptyLine
            if !empty.isEmpty { rects.append(CGRect(x: empty.minX + textInset.width, y: empty.minY + textOriginY, width: caretWidth, height: empty.height)) }
        }
        return rects
    }

    private func joined(_ parts: [CGRect]) -> [CGRect] {
        parts.sorted { $0.minX < $1.minX }.reduce(into: []) { rects, part in
            guard let last = rects.last, part.minX <= last.maxX + 0.5 else { return rects.append(part) }
            rects[rects.count - 1] = last.union(part)
        }
    }

    func pointInSelection(_ point: CGPoint) -> Bool {
        selection.length > 0 && selectionRects().contains { $0.contains(point) }
    }
}
