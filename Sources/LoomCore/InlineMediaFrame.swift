import CLoomBridge
import Foundation

package extension LoomPaintBounds {
    init(_ rect: CGRect) { self.init(x: rect.minX, y: rect.minY, width: rect.width, height: rect.height) }
    var cgFrame: CGRect { CGRect(x: x, y: y, width: width, height: height) }
}

public enum LoomInlineMediaFrame {
    public static func rect(from left: CGFloat, to right: CGFloat, ascent: CGFloat, descent: CGFloat) -> CGRect {
        loom_inline_band(left, right, ascent, descent, 0, 0, true, 0, false, 0).cgFrame
    }

    public static func picture(_ size: CGSize, in frame: CGRect) -> CGRect {
        loom_inline_picture(.init(frame), size.width, size.height).cgFrame
    }

    public static func onPixels(_ rect: CGRect, scale: CGFloat) -> CGRect {
        loom_inline_pixels(.init(rect), scale).cgFrame
    }
}
