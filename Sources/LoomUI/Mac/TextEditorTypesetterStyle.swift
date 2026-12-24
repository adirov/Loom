import AppKit
import LoomCore

extension LoomTextInlineAttachment: TextEditorInlineItem {}

extension TextEditorParagraphStyle {
    init(_ value: Any?) {
        guard let style = value as? NSParagraphStyle else { return }
        switch style.alignment {
        case .left: alignment = .left
        case .right: alignment = .right
        case .center: alignment = .center
        case .justified: isJustified = true
        default: break
        }
        switch style.baseWritingDirection {
        case .leftToRight: baseIsRightToLeft = false
        case .rightToLeft: baseIsRightToLeft = true
        default: break
        }
        firstIndent = style.firstLineHeadIndent
        indent = style.headIndent
        tailIndent = style.tailIndent
        lineSpacing = style.lineSpacing
        spacingBefore = style.paragraphSpacingBefore
        spacing = style.paragraphSpacing
        lineHeightMultiple = style.lineHeightMultiple
        minimumLineHeight = style.minimumLineHeight
        maximumLineHeight = style.maximumLineHeight
    }

    static func aligned(_ value: Any?, toRight: Bool) -> Any {
        let style = NSMutableParagraphStyle()
        if let value = value as? NSParagraphStyle { style.setParagraphStyle(value) }
        style.alignment = toRight ? .right : .natural
        return style
    }

    static func typesetting(_ value: Any?) -> Any? {
        guard let source = value as? NSParagraphStyle else { return nil }
        let style = NSMutableParagraphStyle()
        style.baseWritingDirection = source.baseWritingDirection
        style.tabStops = source.tabStops
        style.defaultTabInterval = source.defaultTabInterval
        return style
    }
}

extension LoomTypesetter {
    static func breaker(_ text: NSAttributedString, offset: Double = 0) -> Breaker { Breaker(text, offset: offset) }
    static func color(_ value: Any?) -> LoomColor? { (value as? NSColor)?.cgColor }
}
