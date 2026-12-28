import Foundation

struct TextEditorLine {
    let range: NSRange
    let rect: CGRect
    let used: CGRect
}

struct TextEditorSegment {
    let range: NSRange
    let line: CGRect
    let bounds: CGRect
    let continues: Bool

    var box: CGRect { CGRect(x: bounds.minX, y: line.minY, width: bounds.width, height: line.height) }
}

struct TextEditorAttachment {
    let value: AnyObject
    let text: String
    let box: InlineAttachmentBox
    let range: NSRange
}

enum TextEditorUnderline {
    case marked
    case clause
}

protocol TextEditorLayout: AnyObject {
    var text: NSAttributedString { get }
    func replace(_ range: NSRange, with text: NSAttributedString)
    func setText(_ text: NSAttributedString)

    var width: CGFloat { get set }
    var linePadding: CGFloat { get }
    var used: CGRect { get }
    var lastEmptyLine: CGRect { get }
    func lineHeight(_ attributes: [NSAttributedString.Key: Any]) -> CGFloat
    func emptyLine(_ attributes: [NSAttributedString.Key: Any]) -> LoomEmptyLine

    func line(at character: Int) -> TextEditorLine
    func segments(of range: NSRange) -> [TextEditorSegment]
    func boxes(of range: NSRange) -> [CGRect]?
    func glyphOrigin(at character: Int) -> CGPoint
    func trailingX(at character: Int) -> CGFloat
    func frame(of range: NSRange) -> CGRect?
    func hit(_ point: CGPoint) -> (character: Int, fraction: CGFloat)

    func bidiLine(_ range: NSRange, in line: TextEditorLine) -> LoomBidiLine?
    func isRightToLeft(at index: Int) -> Bool
    func alignParagraphs(around range: NSRange, interfaceRightToLeft: Bool)
    func aligned(_ attributes: [NSAttributedString.Key: Any], toRight: Bool) -> [NSAttributedString.Key: Any]
    func word(at index: Int) -> NSRange
    func nextWord(from index: Int, forward: Bool) -> Int

    func attachments(in range: NSRange) -> [TextEditorAttachment]
    func underline(_ range: NSRange, _ underline: TextEditorUnderline)
    func clearUnderlines()
    func flag(_ range: NSRange, _ mark: LoomTextCheckingSession.Mark)
    func clearFlags(in range: NSRange)
    func flagState(at index: Int) -> (state: Int, range: NSRange)?
    func flags() -> [(mark: LoomTextCheckingSession.Mark, range: NSRange)]
}

extension TextEditorLayout {
    var linePadding: CGFloat { 0 }

    func setText(_ text: NSAttributedString) { replace(NSRange(location: 0, length: self.text.length), with: text) }

    func emptyLine(_ attributes: [NSAttributedString.Key: Any]) -> LoomEmptyLine {
        let style = TextEditorParagraphStyle(attributes[.paragraphStyle])
        return LoomEmptyLine(edge: style.edge, indent: style.firstIndent, padding: linePadding, width: width)
    }

    func frame(of range: NSRange) -> CGRect? {
        segments(of: range).reduce(nil) { $0?.union($1.bounds) ?? $1.bounds }
    }

    func isRightToLeft(at index: Int) -> Bool {
        LoomWritingDirection.paragraphIsRightToLeft(text, at: index) ?? false
    }

    func aligned(_ attributes: [NSAttributedString.Key: Any], toRight: Bool) -> [NSAttributedString.Key: Any] {
        var result = attributes
        result[.paragraphStyle] = TextEditorParagraphStyle.aligned(attributes[.paragraphStyle], toRight: toRight)
        return result
    }

    func attachments(in range: NSRange) -> [TextEditorAttachment] {
        var found: [TextEditorAttachment] = []
        text.enumerateAttributes(in: range, options: []) { fields, range, _ in
            guard let item = fields[.attachment] as? TextEditorInlineItem else { return }
            found.append(TextEditorAttachment(value: item, text: item.text, box: item.box(in: fields), range: range))
        }
        return found
    }

    func attachmentFrames(inset: CGFloat = 0, top: CGFloat = 0) -> [LoomTextAttachmentFrame] {
        guard text.length > 0 else { return [] }
        return attachments(in: NSRange(location: 0, length: text.length)).flatMap { found -> [LoomTextAttachmentFrame] in
            guard let attachment = found.value as? LoomTextInlineAttachment else { return [] }
            return (found.range.location..<NSMaxRange(found.range)).map { index in
                let frame = found.box.frame(line: line(at: index).rect, glyph: glyphOrigin(at: index), inset: inset, top: top)
                return LoomTextAttachmentFrame(attachment: attachment, range: NSRange(location: index, length: 1), frame: frame)
            }
        }
    }
}

extension TextEditorLayout {
    func boxes(of range: NSRange) -> [CGRect]? { nil }
}
