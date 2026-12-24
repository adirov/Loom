#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomGeometry

public enum LoomPathFillRule { case winding, evenOdd }

public protocol LoomDrawingContext: AnyObject {
    var boundingBoxOfClipPath: CGRect { get }
    func saveGState()
    func restoreGState()
    func translateBy(x: CGFloat, y: CGFloat)
    func scaleBy(x: CGFloat, y: CGFloat)
    func concatenate(_ transform: CGAffineTransform)
    func clip(to rect: CGRect)
    func clip(to rects: [CGRect])
    func clip(using rule: LoomPathFillRule)
    func addRect(_ rect: CGRect)
    func addRects(_ rects: [CGRect])
    func setAllowsAntialiasing(_ allows: Bool)
    func setShouldAntialias(_ antialiases: Bool)
    func setAllowsFontSmoothing(_ allows: Bool)
    func setShouldSmoothFonts(_ smooths: Bool)
    func makeImage() -> LoomPixelImage?
    func setFillColor(_ color: LoomColor)
    func fill(_ rect: CGRect)
}
#endif
