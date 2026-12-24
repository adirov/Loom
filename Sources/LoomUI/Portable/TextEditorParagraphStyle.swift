import Foundation
import LoomCore

struct TextEditorParagraphStyle: Equatable {
    var alignment = LoomEmptyLine.Edge?.none
    var isJustified = false
    var baseIsRightToLeft: Bool?
    var firstIndent: CGFloat = 0
    var indent: CGFloat = 0
    var tailIndent: CGFloat = 0
    var lineSpacing: CGFloat = 0
    var spacingBefore: CGFloat = 0
    var spacing: CGFloat = 0
    var lineHeightMultiple: CGFloat = 0
    var minimumLineHeight: CGFloat = 0
    var maximumLineHeight: CGFloat = 0

    var edge: LoomEmptyLine.Edge { alignment ?? (baseIsRightToLeft == true ? .right : .left) }

    func height(_ body: CGFloat) -> CGFloat {
        let scaled = max(minimumLineHeight, lineHeightMultiple > 0 ? body * lineHeightMultiple : body)
        return maximumLineHeight > 0 ? min(maximumLineHeight, scaled) : scaled
    }
}

protocol TextEditorInlineItem: AnyObject {
    var text: String { get }
    var box: InlineAttachmentBox { get }
}

#if LOOM_PORTABLE
final class TextEditorParagraphValue: LoomAttributeValue {
    let style: TextEditorParagraphStyle

    init(_ style: TextEditorParagraphStyle) { self.style = style }

    override func isEqual(_ object: Any?) -> Bool { (object as? TextEditorParagraphValue)?.style == style }
    override var hash: Int { style.indent.hashValue ^ style.firstIndent.hashValue }
}

extension TextEditorParagraphStyle {
    init(_ value: Any?) { self = (value as? TextEditorParagraphValue)?.style ?? Self() }

    static func aligned(_ value: Any?, toRight: Bool) -> Any {
        var style = Self(value)
        style.alignment = toRight ? .right : nil
        style.isJustified = false
        return TextEditorParagraphValue(style)
    }

    static func typesetting(_ value: Any?) -> Any? { nil }
}

extension LoomTypesetter {
    static func color(_ value: Any?) -> LoomColor? { LoomCoreTextBackend.color(value) }
}
#endif
