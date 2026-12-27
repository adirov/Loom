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

    public var attachmentFrames: [LoomTextAttachmentFrame] { lines.attachmentFrames(inset: textInset.width, top: textOriginY) }

    func reportAttachmentFrames() {
        guard let onAttachmentFrames else { return }
        let frames = attachmentFrames
        guard frames != reportedAttachmentFrames else { return }
        reportedAttachmentFrames = frames
        onAttachmentFrames(frames)
    }
}
