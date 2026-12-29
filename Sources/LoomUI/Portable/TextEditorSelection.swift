import CLoomBridge
import Foundation
import LoomCore
import LoomGeometry

extension LoomEditorMotion {
    var vertical: Bool { kind == LOOM_MOTION_VERTICAL }
    func target(_ editor: LoomTextEditor) -> Int { editor.target(self) }
}

extension LoomTextEditor {
    public func select(_ range: NSRange) {
        unmark()
        setSelection(clamp(range), user: true)
    }

    public var caretIsUpstream: Bool { isUpstream(at: head) && isSoftLineStart(head) }

    func isUpstream(at index: Int) -> Bool {
        upstreamIndex == index && head == index
    }

    func movement(for name: String) -> LoomEditorMotion? {
        let count = name.utf8.count
        let motion = name.withCString { loom_editor_motion($0, count) }
        return motion.kind == 0 ? nil : motion
    }

    fileprivate func target(_ motion: LoomEditorMotion) -> Int {
        let rtl = motion.visual && isRightToLeftParagraph(at: head)
        if motion.kind == LOOM_MOTION_CHARACTER, !motion.extending, anchor != head {
            return LoomWritingDirection.edge(of: selection, right: motion.forward, rightToLeft: rtl)
        }
        let direction = loom_editor_direction(anchor, head, motion.forward, rtl, motion.extending)
        let forward = direction.forward
        switch motion.kind {
        case LOOM_MOTION_CHARACTER:
            return motion.visual ? visualTarget(right: motion.forward, forward: forward) : horizontalTarget(forward: forward)
        case LOOM_MOTION_VERTICAL:
            return verticalTarget(from: direction.origin, down: forward, page: motion.page)
        case LOOM_MOTION_WORD:
            return head == (forward ? length : 0) ? head : lines.nextWord(from: head, forward: forward)
        case LOOM_MOTION_LINE:
            return lineTarget(end: forward)
        case LOOM_MOTION_PARAGRAPH:
            return forward ? paragraphEnd(at: head) : paragraphRange(at: head).location
        case LOOM_MOTION_PARAGRAPH_STEP:
            return LoomFieldCaret.paragraphStep(in: characters, from: head, forward: forward)
        case LOOM_MOTION_PARAGRAPH_FORWARD:
            let end = paragraphEnd(at: head)
            return end > head ? end : paragraphEnd(at: NSMaxRange(paragraphRange(at: end)))
        case LOOM_MOTION_DOCUMENT:
            return forward ? length : 0
        default:
            return head
        }
    }

    func horizontalTarget(forward: Bool) -> Int {
        let text = characters
        if forward {
            return head >= text.length ? text.length : NSMaxRange(text.rangeOfComposedCharacterSequence(at: head))
        }
        return head == 0 ? 0 : text.rangeOfComposedCharacterSequence(at: head - 1).location
    }

    private func visualTarget(right: Bool, forward: Bool) -> Int {
        let upstream = isUpstream(at: head), text = characters, current = line(at: head, upstream: upstream), bidi = current.flatMap(bidiLine).flatMap { $0.holdsCaret(at: head) ? $0 : nil }
        var target = bidi?.target(from: head, upstream: upstream, right: right, text: text) ?? (index: horizontalTarget(forward: forward), upstream: false)
        if let landed = line(at: target.index, upstream: target.upstream), landed.range != current?.range {
            if let other = bidiLine(in: landed) {
                let inward = forward != other.rightToLeftBase
                target = other.step(from: inward ? -.infinity : .infinity, right: inward, text: text) ?? target
            } else if target.upstream {
                target = (text.rangeOfComposedCharacterSequence(at: target.index - 1).location, false)
            }
        }
        pendingUpstream = target.upstream
        return target.index
    }

    private func lineTarget(end: Bool) -> Int {
        guard let range = line(at: head, upstream: caretIsUpstream)?.range else { return length }
        guard end else { return range.location }
        let limit = NSMaxRange(range)
        let trailing = min(range.length, breakLength(before: limit))
        let target = loom_editor_line_end(limit, trailing, length)
        pendingUpstream = target.upstream
        return target.index
    }

    private func verticalTarget(from origin: Int, down: Bool, page: Bool) -> Int {
        let caret = caretRectInContainer(at: origin, upstream: isUpstream(at: origin))
        let visible = page ? (view.map { $0.bounds.intersection($0.visibleRect).height } ?? viewport?.height ?? 0) : 0
        let goal = loom_editor_vertical(caret.minX, caret.minY, caret.height, verticalGoal != nil, Double(verticalGoal?.x ?? 0), Double(verticalGoal?.y ?? 0),
                                        down, page, page ? lines.used.maxY : 0, visible, page ? lines.lineHeight(defaultAttributes) : 0)
        let point = CGPoint(x: goal.x, y: goal.y)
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
            return loom_editor_wrap_caret(.init(line), caretWidth, lines.trailingX(at: index - 1)).editorFrame
        }
        if index == length, length == 0 || breakLength(before: length) > 0 {
            let line = lines.lastEmptyLine
            var empty = lines.emptyLine(typingAttributes)
            if line.width > 0 { empty.width = line.width }
            return CGRect(x: line.minX + empty.caretX(caretWidth: caretWidth), y: length == 0 ? 0 : line.minY,
                          width: caretWidth, height: lines.lineHeight(typingAttributes))
        }
        let whole = lines.line(at: index < length ? index : index - 1), line = LoomControlRect(whole.rect)
        if let bidi = bidiLine(in: whole), bidi.holdsCaret(at: index) {
            let pair = bidi.caret(index)
            return loom_editor_bidi_caret(line, caretWidth, pair.primary, pair.secondary, upstream).editorFrame
        }
        let x = index < length ? lines.glyphOrigin(at: index).x : lines.trailingX(at: index - 1)
        return loom_editor_line_caret(line, caretWidth, x, index < length).editorFrame
    }

    public func index(at point: CGPoint) -> Int {
        indexInContainer(at: inContainer(point))
    }

    private func inContainer(_ point: CGPoint) -> CGPoint {
        CGPoint(x: point.x - textInset.width, y: point.y - textOriginY)
    }

    func indexInContainer(at point: CGPoint) -> Int {
        if length == 0 || point.y < 0 { return 0 }
        if loom_editor_past_end(point.y, lines.used.maxY, .init(lines.lastEmptyLine)) { return length }
        let hit = lines.hit(point)
        guard hit.character < length else { return length }
        let text = characters
        if text.character(at: hit.character) == 10 { return hit.character }
        if let bidi = bidiIndex(at: point, character: hit.character) { return bidi }
        let composed = text.rangeOfComposedCharacterSequence(at: hit.character)
        return loom_editor_snap(composed.location, composed.length, hit.fraction)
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
        return loom_editor_upstream(at.x, at.y, caret.minX, caret.minY, other.minX, isSoftLineStart(index))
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
        var rects: [CGRect] = [], parts: [LoomControlRect] = []
        for segment in lines.segments(of: range) {
            if segment.continues, segment.range.location >= paragraphEnd {
                paragraphEnd = NSMaxRange(paragraphRange(at: segment.range.location))
                rightToLeft = isRightToLeftParagraph(at: segment.range.location)
            }
            let band = LoomEditorBand(line: .init(segment.line), dx: textInset.width, dy: textOriginY, continues: segment.continues, rtl: rightToLeft)
            if mixes, let boxes = lines.boxes(of: segment.range) {
                parts.removeAll(keepingCapacity: true)
                for box in boxes { parts.append(.init(box)) }
                if segment.continues { parts.append(.init(lines.frame(of: lines.line(at: segment.range.location).range) ?? segment.bounds)) }
                let count = parts.count
                let used = loom_editor_parts(band, &parts, count)
                for part in parts.prefix(used) { rects.append(part.editorFrame) }
            } else {
                let pair = loom_editor_band(band, .init(segment.bounds))
                rects.append(pair.first.editorFrame)
                if pair.paired { rects.append(pair.second.editorFrame) }
            }
        }
        if breakLength(before: length) > 0, NSMaxRange(range) == length {
            let empty = lines.lastEmptyLine
            if !empty.isEmpty { rects.append(CGRect(x: empty.minX + textInset.width, y: empty.minY + textOriginY, width: caretWidth, height: empty.height)) }
        }
        return rects
    }

    func pointInSelection(_ point: CGPoint) -> Bool {
        selection.length > 0 && selectionRects().contains { $0.contains(point) }
    }
}

private extension LoomControlRect {
    var editorFrame: CGRect { CGRect(x: x, y: y, width: width, height: height) }
}
