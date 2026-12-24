import Foundation

public struct LoomTextAttachmentFrame: Equatable {
    public let attachment: LoomTextInlineAttachment
    public let range: NSRange
    public let frame: CGRect

    public static func == (lhs: LoomTextAttachmentFrame, rhs: LoomTextAttachmentFrame) -> Bool {
        lhs.attachment === rhs.attachment && lhs.range == rhs.range && lhs.frame == rhs.frame
    }
}

extension LoomTextEditor {
    public func attachmentString(_ attachment: LoomTextInlineAttachment) -> NSAttributedString {
        var attributes = typingAttributes
        attributes[.attachment] = attachment
        return NSAttributedString(string: "\u{FFFC}", attributes: attributes)
    }

    @discardableResult
    public func insertAttachment(_ attachment: LoomTextInlineAttachment) -> Bool {
        unmark()
        return edit(.other, replacing: selection, with: attachmentString(attachment), checks: true)
    }

    public var attachmentFrames: [LoomTextAttachmentFrame] {
        guard length > 0 else { return [] }
        return lines.attachments(in: NSRange(location: 0, length: length)).flatMap { found -> [LoomTextAttachmentFrame] in
            guard let attachment = found.value as? LoomTextInlineAttachment else { return [] }
            return (found.range.location..<NSMaxRange(found.range)).map { index in
                let frame = found.box.frame(line: lines.line(at: index).rect, glyph: lines.glyphOrigin(at: index), inset: textInset.width, top: textOriginY)
                return LoomTextAttachmentFrame(attachment: attachment, range: NSRange(location: index, length: 1), frame: frame)
            }
        }
    }

    func reportAttachmentFrames() {
        guard let onAttachmentFrames else { return }
        let frames = attachmentFrames
        guard frames != reportedAttachmentFrames else { return }
        reportedAttachmentFrames = frames
        onAttachmentFrames(frames)
    }
}
