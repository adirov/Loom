import CLoomBridge
import Foundation
import LoomCore

public enum LoomWritingDirection {
    public static func resolvesRightToLeft(_ paragraph: String) -> Bool { LoomTextDirection.startsRightToLeft(paragraph) }

    static func isRightToLeft(_ paragraph: String, style: TextEditorParagraphStyle) -> Bool {
        style.baseIsRightToLeft ?? resolvesRightToLeft(paragraph)
    }

    static func paragraphIsRightToLeft(_ text: NSAttributedString, characters shared: NSString? = nil, at index: Int) -> Bool? {
        let characters = shared ?? text.string as NSString
        return paragraphContents(characters, at: index).map { contents in
            let style = contents.location < text.length ? text.attribute(.paragraphStyle, at: contents.location, effectiveRange: nil) : nil
            return isRightToLeft(characters.substring(with: contents), style: TextEditorParagraphStyle(style))
        }
    }

    static func paragraphAlignmentChanges(in text: NSAttributedString, paragraph: NSRange, rightToLeft: Bool) -> [(range: NSRange, value: Any)] {
        var changes: [(range: NSRange, value: Any)] = []
        text.enumerateAttribute(.paragraphStyle, in: paragraph, options: []) { value, range, _ in
            let style = TextEditorParagraphStyle(value)
            guard style.isJustified || style.alignment != (rightToLeft ? .right : nil) else { return }
            changes.append((range, TextEditorParagraphStyle.aligned(value, toRight: rightToLeft)))
        }
        return changes
    }

    static func paragraphContents(_ text: NSString, at index: Int) -> NSRange? {
        guard index >= 0, index <= text.length, text.length > 0 else { return nil }
        var start = 0, end = 0, contentsEnd = 0
        text.getParagraphStart(&start, end: &end, contentsEnd: &contentsEnd, for: NSRange(location: index, length: 0))
        return end > start ? NSRange(location: start, length: contentsEnd - start) : nil
    }

    static func edge(of selection: NSRange, right: Bool, rightToLeft: Bool) -> Int {
        loom_editor_direction(selection.location, NSMaxRange(selection), right, rightToLeft, false).origin
    }
}

struct LoomEmptyLine {
    enum Edge { case left, right, center }

    var edge: Edge
    var indent: CGFloat
    var padding: CGFloat
    var width: CGFloat

    func caretX(caretWidth: CGFloat) -> CGFloat {
        switch edge {
        case .left: return indent + padding
        case .right: return max(padding, width - padding - caretWidth)
        case .center: return max(padding, (width - caretWidth) / 2)
        }
    }
}
