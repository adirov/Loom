#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

public final class LoomHostAppearance {
    public static let light = LoomHostAppearance(isDark: false)
    public static let dark = LoomHostAppearance(isDark: true)

    public let isDark: Bool

    private init(isDark: Bool) { self.isDark = isDark }

    public func performAsCurrentDrawingAppearance(_ block: () -> Void) { block() }
}

public extension LoomHost {
    var appKitView: LoomHostView? { self as? LoomHostView }
}

public extension LoomView {
    var effectiveAppearance: LoomHostAppearance { theme.isDark ? .dark : .light }

    var needsDisplay: Bool {
        get { contextPaint?.isStale ?? false }
        set {
            guard newValue else { return }
            contextPaint?.invalidate()
            LoomHostMotion.requestFrame(in: window)
        }
    }

    func backingAlignedRect(_ rect: CGRect, options: AlignmentOptions) -> CGRect {
        let scale = max(1, backingScaleFactor)
        let device = CGRect(x: rect.minX * scale, y: rect.minY * scale, width: rect.width * scale, height: rect.height * scale)
        let aligned = NSIntegralRectWithOptions(device, options)
        return CGRect(x: aligned.minX / scale, y: aligned.minY / scale, width: aligned.width / scale, height: aligned.height / scale)
    }
}
#endif
