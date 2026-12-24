import Foundation
import LoomGeometry

enum TextEditorPaint: Equatable {
    case selection(CGRect, focused: Bool)
    case text(CGPoint)
    case flags(LoomTextCheckingSession.Mark, [LoomRect])
    case caret(CGRect)
}

extension LoomTextEditor {
    func basePaint(_ rects: [CGRect]) -> [TextEditorPaint] {
        var items = rects.map { TextEditorPaint.selection($0, focused: focused) }
        items.append(.text(CGPoint(x: textInset.width, y: textOriginY)))
        items.append(contentsOf: flagPaint())
        if let dropCaretIndex { items.append(.caret(caretRect(at: dropCaretIndex))) }
        return items
    }

    private var caretPlace: CGRect? { selection.length == 0 ? caretRect(at: selection.location) : nil }

    func caretPaint() -> [TextEditorPaint] { caretPaint(caretPlace) }

    private func caretPaint(_ place: CGRect?) -> [TextEditorPaint] {
        guard let place, focused, caretVisible, isEditable else { return [] }
        return [.caret(place)]
    }

    private func flagPaint() -> [TextEditorPaint] {
        guard length > 0 else { return [] }
        let flags = lines.flags()
        return [LoomTextCheckingSession.Mark.spelling, .grammar].compactMap { mark in
            let dots = flags.filter { $0.mark == mark }.flatMap { dotRects(under: $0.range) }
            return dots.isEmpty ? nil : .flags(mark, dots)
        }
    }

    private func dotRects(under range: NSRange) -> [LoomRect] {
        lines.segments(of: range).flatMap {
            LoomTextCheckingSession.underlineDotRects(
                lineMinY: Double($0.line.minY),
                lineMaxY: Double($0.line.maxY),
                baselineOffsetY: Double(lines.glyphOrigin(at: $0.range.location).y),
                boundsMinX: Double($0.bounds.minX),
                boundsMaxX: Double($0.bounds.maxX),
                insetX: Double(textInset.width),
                originY: Double(textOriginY)
            )
        }
    }

    func refresh() {
        needsFullRedraw = true
        refreshSelection()
    }

    func refreshSelection() {
        paintIsCurrent = false
        publishPaint()
    }

    func restartBlink() {
        blinkTimer?.invalidate()
        blinkTimer = nil
        caretVisible = true
        guard focused, caretBlinkInterval > 0, viewport != nil else { return }
        let timer = Timer(timeInterval: caretBlinkInterval, repeats: true) { [weak self] _ in
            self?.blinkCaret()
        }
        RunLoop.main.add(timer, forMode: .common)
        blinkTimer = timer
    }

    func blinkCaret() {
        caretVisible.toggle()
        publishPaint()
    }

    func publishPaint() {
        guard viewport != nil else { return }
        let rects = selectionRects()
        let base = paintIsCurrent ? nil : basePaint(rects)
        paintIsCurrent = true
        let place = caretPlace, caret = caretPaint(place)
        var area = place ?? CGRect.null
        for rect in rects { area = area.union(rect) }
        if let dropCaretIndex { area = area.union(caretRect(at: dropCaretIndex)) }
        invalidatedArea = needsFullRedraw ? nil : area.union(paintedArea).insetBy(dx: -2, dy: -2)
        needsFullRedraw = false
        paintedArea = area
        display(base, caret: caret, invalidating: invalidatedArea)
    }
}
