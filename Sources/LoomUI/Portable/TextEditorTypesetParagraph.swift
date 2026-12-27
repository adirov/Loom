import Foundation
import LoomGeometry
import LoomCore

public struct LoomEditorLineRules {
    public var line: (_ proposed: CGRect, _ character: Int) -> CGRect
    public var before: (_ character: Int) -> CGFloat
    public var after: (_ character: Int) -> CGFloat

    public init(line: @escaping (_ proposed: CGRect, _ character: Int) -> CGRect, before: @escaping (_ character: Int) -> CGFloat, after: @escaping (_ character: Int) -> CGFloat) {
        (self.line, self.before, self.after) = (line, before, after)
    }
}

struct TextEditorTypesetSettings {
    static let unlimited: CGFloat = 10_000_000

    var width: CGFloat
    var padding: CGFloat
    var rules: LoomEditorLineRules?
    var inks = TextEditorMarks<LoomColor>()
    var isOneLine = false

    func rect(height: CGFloat, character: Int) -> CGRect {
        let full = CGRect(x: 0, y: 0, width: width > 0 ? width : Self.unlimited, height: height)
        guard let rect = rules?.line(full, character) else { return full }
        return CGRect(x: rect.minX, y: 0, width: rect.width, height: height)
    }

    func edges(_ rect: CGRect, _ style: TextEditorParagraphStyle, isFirst: Bool) -> TextEditorTypesetLine.Edges {
        let left = rect.minX + padding + (isFirst ? style.firstIndent : style.indent)
        let right = style.tailIndent > 0 ? rect.minX + padding + style.tailIndent : rect.maxX - padding + style.tailIndent
        return TextEditorTypesetLine.Edges(left: left, right: max(left, right))
    }

    func before(_ style: TextEditorParagraphStyle, isFirst: Bool, character: Int) -> CGFloat {
        rules?.before(character) ?? (isFirst ? 0 : style.spacingBefore)
    }
}

struct TextEditorTypesetWindow {
    static let length = 512
    static let margin = 256

    var start: Int
    var top: CGFloat
    let reach: Int
    let end: Int
    let height: CGFloat
    let lines: [TextEditorTypesetLine]
    let items: [(location: Int, box: InlineAttachmentBox)]

    func line(at character: Int) -> TextEditorTypesetLine {
        lines[max(0, lines.prefixEnd { $0.range.location <= character } - 1)]
    }

    func line(atHeight y: CGFloat) -> TextEditorTypesetLine {
        lines[max(0, lines.prefixEnd { $0.frame.rect.minY <= y } - 1)]
    }

    func drop(at character: Int) -> CGFloat {
        items.first { $0.location == character }?.box.spacer.descent ?? 0
    }

    fileprivate func moved(_ offset: Int, top: CGFloat) -> Self {
        var window = self
        window.start += offset
        window.top = top
        return window
    }
}

final class TextEditorTypesetParagraph {
    typealias Edit = (location: Int, length: Int, delta: Int)

    static let lineBreaks = CharacterSet(charactersIn: "\n\u{B}\u{C}\r\u{85}\u{2028}\u{2029}")

    let windows: [TextEditorTypesetWindow]
    let height: CGFloat
    let used: CGRect
    let isFirst: Bool
    let hasSpaceBefore: Bool
    private let style: NSObject?
    private let isRightToLeft: Bool

    init(_ storage: NSMutableAttributedString, _ range: NSRange, isFirst: Bool, settings: TextEditorTypesetSettings, heights: TextEditorFontHeights,
         previous: (paragraph: TextEditorTypesetParagraph, edit: Edit)? = nil) {
        let typesetting = TextEditorTypesetting(storage, range, isFirst: isFirst, settings: settings, heights: heights)
        var windows: [TextEditorTypesetWindow] = []
        var height: CGFloat = 0, start = 0
        var reused = previous
        if let old = previous?.paragraph, old.isFirst != isFirst || old.style != typesetting.value || old.isRightToLeft != typesetting.isRightToLeft || settings.rules != nil { reused = nil }
        while start < range.length {
            var stop: Int?
            if let reused {
                let old = reused.paragraph.windows, edit = reused.edit, isAfter = start > edit.location + edit.length
                let from = isAfter ? start - edit.delta : start, index = old.prefixEnd { $0.start < from }
                if index < old.count, old[index].start == from, isAfter || from + old[index].reach < edit.location {
                    for window in isAfter ? old[index...] : old[index...index] {
                        windows.append(window.moved(start - from, top: height))
                        height += window.height
                    }
                    guard let last = windows.last, !isAfter else { break }
                    start = last.start + last.end
                    continue
                }
                let next = old.prefixEnd { $0.start + edit.delta <= max(start, edit.location + edit.length) }
                if next < old.count { stop = old[next].start + edit.delta - start }
            }
            let window = typesetting.window(from: start, top: height, stop: stop)
            windows.append(window)
            height += window.height
            start += window.end
        }
        self.windows = windows
        self.height = height
        used = windows.reduce(.null) { used, window in window.lines.reduce(used) { $0.union($1.frame.used.offsetBy(dx: 0, dy: window.top)) } }
        self.isFirst = isFirst
        hasSpaceBefore = typesetting.style.spacingBefore != 0
        style = typesetting.value
        isRightToLeft = typesetting.isRightToLeft
    }

    func window(at character: Int) -> TextEditorTypesetWindow {
        windows[max(0, windows.prefixEnd { $0.start <= character } - 1)]
    }

    func window(atHeight y: CGFloat) -> TextEditorTypesetWindow {
        windows[max(0, windows.prefixEnd { $0.top <= y } - 1)]
    }
}
