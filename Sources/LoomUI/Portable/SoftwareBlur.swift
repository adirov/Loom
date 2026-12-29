import CLoomBridge
import Foundation

enum LoomSoftwarePasses {
    static let maxPixels = 4096 * 4096
    static let maxSigma: Float = 16

    struct Bitmap {
        var width: Int
        var height: Int
        var pixels: [Float]
    }

    static func bitmap(bytes: [UInt8], width: Int, height: Int, stride: Int) -> Bitmap? {
        guard width > 0, height > 0, width <= maxPixels / height else { return nil }
        let rowBytes = width * 4
        guard stride >= rowBytes, bytes.count >= rowBytes, height - 1 <= (bytes.count - rowBytes) / stride else { return nil }
        var pixels = [Float](repeating: 0, count: width * height * 4)
        guard loom_pixels_floats(bytes, bytes.count, width, height, stride, &pixels, pixels.count) == LOOM_BRIDGE_DONE else { return nil }
        return Bitmap(width: width, height: height, pixels: pixels)
    }

    static func rgbaBytes(_ bitmap: Bitmap) -> [UInt8] {
        var bytes = [UInt8](repeating: 0, count: bitmap.pixels.count)
        report(loom_pixels_bytes(bitmap.pixels, bitmap.pixels.count, &bytes, bytes.count))
        return bytes
    }

    static func downscaleFactor(largestRadius: Float, width: Int, height: Int, scale: CGFloat) -> Int {
        var factor = 1
        while largestRadius * Float(scale) / Float(factor) > maxSigma, width / (factor * 2) >= 2, height / (factor * 2) >= 2 { factor *= 2 }
        return factor
    }

    static func blur(_ bitmap: inout Bitmap, radius: Float, radiusY: Float, within: SIMD4<Float>?, extendsEdges: Bool,
                     linearLight: Bool, size: CGSize, scale: CGFloat) {
        let rect = within ?? .zero
        let look = LoomPixelBlur(radius: radius, radius_y: radiusY, left: rect.x, top: rect.y, right: rect.z, bottom: rect.w,
                                 width: Double(size.width), height: Double(size.height), scale: Double(scale),
                                 has_rect: within != nil, extends_edges: extendsEdges, linear_light: linearLight)
        report(loom_pixels_blur(&bitmap.pixels, bitmap.pixels.count, bitmap.width, bitmap.height, look))
    }

    static func report(_ state: UInt32) {
        #if DEBUG
        if state != LOOM_BRIDGE_DONE { failure }
        #endif
    }

    #if DEBUG
    private static let failure: Void = NSLog("Loom: rust/pixels refused a blur, the picture stays as it was")
    #endif
}
