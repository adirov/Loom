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
    var used: CGRect { get }
    var lastEmptyLine: CGRect { get }
    func lineHeight(_ attributes: [NSAttributedString.Key: Any]) -> CGFloat
    func emptyLine(_ attributes: [NSAttributedString.Key: Any]) -> LoomEmptyLine

    func line(at character: Int) -> TextEditorLine
    func segments(of range: NSRange) -> [TextEditorSegment]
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
