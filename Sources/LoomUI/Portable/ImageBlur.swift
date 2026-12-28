import CLoomBridge
import Foundation

enum LoomImageBlur {
    static func kernelSize(radius: Double) -> Int? {
        guard radius.isFinite else { return nil }
        let raw = max(3, (radius * 3 * sqrt(2 * .pi) / 4).rounded())
        guard let k = UInt32(exactly: raw) else { return nil }
        return Int(k | 1)
    }

    static func boxBlurARGB8888(_ pixels: inout [UInt8], width: Int, height: Int, bytesPerRow: Int, kernel: Int, passes: Int = 3) {
        guard width > 0, height > 0, bytesPerRow > 0, kernel >= 3, passes > 0 else { return }
        LoomSoftwarePasses.report(loom_pixels_box_blur(&pixels, pixels.count, width, height, bytesPerRow, kernel, passes))
    }
}
