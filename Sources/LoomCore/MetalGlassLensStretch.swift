import Foundation

public struct MetalGlassLensStretchLaw: Sendable {
    public var maxStretch = 4.232306
    public var accelerationScale = 3130.0
    public var velocitySmoothing1 = 0.4372402
    public var velocitySmoothing2 = 0.2328377
    public var accelerationSmoothing = 0.3302751
    public var referenceFrame = 1.0 / 160
    public var stiffness = 200.0
    public var dampingFraction = 0.56
    public var quantum = 1.0 / 300
}
