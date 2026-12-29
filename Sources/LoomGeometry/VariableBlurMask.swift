import CLoomBridge
import Foundation

public enum LoomVariableBlurMask {
    public enum Fade: Equatable {
        case bottom
        case top
    }

    public static let captureDensity: CGFloat = 1.5

    public static func maskHeight(for height: CGFloat) -> CGFloat {
        max(1, min(2048, height))
    }

    public struct GradientStop: Equatable {
        public let location: CGFloat
        public let alpha: CGFloat
    }

    public static let gradientStops: [GradientStop] = {
        var n = [Double](repeating: 0, count: 180)
        _ = loom_blur_stops(&n, n.count)
        return stride(from: 0, to: n.count, by: 2).map { GradientStop(location: n[$0], alpha: n[$0 + 1]) }
    }()

    public struct Layout: Equatable {
        public let gradientFrame: CGRect
        public let solidFrame: CGRect
        public let gradientStart: CGPoint
        public let gradientEnd: CGPoint
    }

    public static func layout(size: CGSize, height: CGFloat, edgeSize: CGFloat, fade: Fade) -> Layout {
        let n = loom_blur_frames(Double(size.width), Double(size.height), Double(height), Double(edgeSize), fade == .top)
        func rect(_ r: LoomBlurRect) -> CGRect { CGRect(x: r.x, y: r.y, width: r.width, height: r.height) }
        let gradientFrame = rect(n.gradient)
        let inverted = fade == .top
        return Layout(gradientFrame: gradientFrame, solidFrame: rect(n.solid),
                      gradientStart: CGPoint(x: 0, y: inverted ? gradientFrame.maxY : gradientFrame.minY),
                      gradientEnd: CGPoint(x: 0, y: inverted ? gradientFrame.minY : gradientFrame.maxY))
    }
}
