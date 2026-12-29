import CLoomBridge
import Foundation

enum LoomBlurKernel {
    static func taps(sigma: Float) -> [Float] {
        var taps = [Float](repeating: 0, count: 128)
        let count = loom_pixels_kernel(sigma, true, &taps, taps.count)
        taps.removeLast(taps.count - count)
        return taps
    }
}
