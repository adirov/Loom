import Foundation
import LoomCore
import LoomGeometry

enum LoomEffectGeometry {
    static func drawnBoxContentsRect(size: CGSize, scale: CGFloat) -> CGRect {
        guard let (pw, ph) = LoomRuntimeLimits.bitmap(width: size.width, height: size.height, scale: scale) else {
            return CGRect(x: 0, y: 0, width: 1, height: 1)
        }
        let w = CGFloat(pw + 2), h = CGFloat(ph + 2)
        return CGRect(x: 1 / w, y: 1 / h, width: CGFloat(pw) / w, height: CGFloat(ph) / h)
    }

    static func fit(_ box: CGRect, in bounds: CGRect) -> CGAffineTransform { LoomPathPlacement.fit(box, in: bounds.size) }
    static func pathTransform(boundingBox: CGRect, in bounds: CGRect, contentMode: String) -> CGAffineTransform { LoomPathPlacement.transform(boundingBox: boundingBox, in: bounds.size, contentMode: contentMode) }

    static func isBoundsKeyPath(_ keyPath: String?) -> Bool {
        guard let keyPath else { return false }
        return keyPath == "bounds" || keyPath == "bounds.size" || keyPath.hasPrefix("bounds.size.")
    }
}
