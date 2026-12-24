import Foundation
import LoomCore
@testable import LoomUI
#if canImport(AppKit) && !LOOM_PORTABLE
import AppKit
#endif

enum TextEditorSample {
    struct Random: RandomNumberGenerator {
        var state: UInt64

        mutating func next() -> UInt64 {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return state ^ (state >> 29)
        }
    }

    final class Item: LoomAttributeValue, TextEditorInlineItem {
        let text = "smile"
        let box: InlineAttachmentBox

        init(_ width: CGFloat, _ height: CGFloat, offset: CGFloat) { box = InlineAttachmentBox(size: CGSize(width: width, height: height), baselineOffset: offset) }
    }

    static let fonts: [LoomFont] = [.systemFont(ofSize: 13), .systemFont(ofSize: 13), .boldSystemFont(ofSize: 17)]
    static let latin = ["The", "quick", "brown", "fox,", "well-known", "(note)", "3.14", "Съешь", "ещё", "мягких", "булок."]
    static let wide = ["👍🏽", "👨‍👩‍👧", "🇫🇷", "❤️", "今天天气很好，", "公园散步", "日本語", "e\u{301}te\u{301}"]
    static let bidi = ["مرحبا", "سلام", "لا", "١٢٣", "שלום", "עולם", "(בדיקה)", "123", "abc"]

    static func plain(_ text: String, size: CGFloat = 13, _ change: (inout TextEditorParagraphStyle) -> Void = { _ in }) -> NSAttributedString {
        var style = TextEditorParagraphStyle(nil)
        change(&style)
        return NSAttributedString(string: text, attributes: [.font: LoomFont.systemFont(ofSize: size), .paragraphStyle: value(style)])
    }

    static func inline(_ item: Item, size: CGFloat = 13) -> NSAttributedString {
        NSAttributedString(string: "\u{FFFC}", attributes: [.font: LoomFont.systemFont(ofSize: size), .attachment: item])
    }

    static func joined(_ parts: NSAttributedString...) -> NSAttributedString {
        parts.reduce(into: NSMutableAttributedString(string: "")) { $0.append($1) }
    }

    static func random(_ random: inout Random, words: Int, breaks: Bool = true) -> NSAttributedString {
        let result = NSMutableAttributedString(string: "")
        for _ in 0..<words {
            let word = [latin, latin, wide, bidi].randomElement(using: &random)?.randomElement(using: &random) ?? ""
            let space = [" ", " ", "  ", ""].randomElement(using: &random) ?? "", end = breaks && Int.random(in: 0..<8, using: &random) == 0 ? ["\n", "\r\n", "\n\n"].randomElement(using: &random) ?? "" : ""
            result.append(NSAttributedString(string: word + space + end, attributes: [.font: fonts.randomElement(using: &random) ?? fonts[0]]))
            if Int.random(in: 0..<12, using: &random) == 0 { result.append(inline(Item(20, 24, offset: 4))) }
        }
        return result
    }

    static func value(_ style: TextEditorParagraphStyle) -> Any {
        #if canImport(AppKit) && !LOOM_PORTABLE
        let value = NSMutableParagraphStyle()
        value.alignment = style.isJustified ? .justified : style.alignment == .right ? .right : style.alignment == .center ? .center : style.alignment == .left ? .left : .natural
        value.firstLineHeadIndent = style.firstIndent
        value.headIndent = style.indent
        value.tailIndent = style.tailIndent
        value.lineSpacing = style.lineSpacing
        value.paragraphSpacingBefore = style.spacingBefore
        value.paragraphSpacing = style.spacing
        value.lineHeightMultiple = style.lineHeightMultiple
        value.minimumLineHeight = style.minimumLineHeight
        value.maximumLineHeight = style.maximumLineHeight
        return value
        #else
        return TextEditorParagraphValue(style)
        #endif
    }
}

extension TextEditorTypesetterLayout {
    convenience init(_ text: NSAttributedString, width: CGFloat, padding: CGFloat = 0) {
        self.init(width: width, padding: padding)
        setText(text)
    }

    var lines: [TextEditorLine] {
        var lines: [TextEditorLine] = []
        var end = 0
        while end < text.length {
            lines.append(line(at: end))
            end = NSMaxRange(lines[lines.count - 1].range)
        }
        return lines
    }

    var pieces: [String] { lines.map { (text.string as NSString).substring(with: $0.range) } }
}
