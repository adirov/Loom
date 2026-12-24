#if LOOM_PORTABLE
import Foundation
import LoomCore

public final class LoomTextInlineAttachment: LoomAttributeValue {
    public let identifier: String
    public let size: CGSize
    public let baselineOffset: CGFloat
    public let text: String
    public let payload: Any?

    public init(identifier: String, size: CGSize, baselineOffset: CGFloat = 0, text: String, payload: Any? = nil) {
        self.identifier = identifier
        self.size = size
        self.baselineOffset = baselineOffset
        self.text = text
        self.payload = payload
        super.init()
    }

    var box: InlineAttachmentBox { InlineAttachmentBox(size: size, baselineOffset: baselineOffset) }
}
#endif
