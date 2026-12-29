import CLoomBridge
import Foundation
import LoomGeometry

public enum LoomGlassPressAnswer {
    case glass(Element)
    case outside
    case nobody
}

public enum LoomGlassTouchPlan {
    public static func isInteractive(_ e: Element) -> Bool { isInteractive(e.style.backdrop) }

    package static func isInteractive(_ value: Value) -> Bool {
        guard case let .record(backdrop) = value, backdrop["material"]?.text == "glass" else { return false }
        return backdrop["interactive"]?.isTruthy == true
    }

    public static func target(_ e: Element) -> Element? {
        var next: Element? = e
        while let x = next {
            if isInteractive(x) { return x }
            next = x.parent
        }
        return ancestorPressed(e)
    }

    public static func answer(to e: Element) -> LoomGlassPressAnswer {
        guard !e.style.disabled else { return .nobody }
        guard let glass = target(e) else { return .outside }
        return glass.style.disabled ? .nobody : .glass(glass)
    }

    public static func ancestorPressed(_ e: Element) -> Element? {
        for child in e.children {
            if isInteractive(child), case let .record(backdrop) = child.style.backdrop, backdrop["ancestorPress"]?.isTruthy == true { return child }
            if child.kind.isTransparent, let found = ancestorPressed(child) { return found }
        }
        return nil
    }

    public static func delta(from start: CGPoint, to point: CGPoint, tracking: Bool) -> CGPoint {
        tracking ? CGPoint(x: point.x - start.x, y: point.y - start.y) : .zero
    }

    public static func stretch(size: CGSize, tracking: Bool, delta: CGPoint, lift: Double = 4) -> LoomGlassStretch {
        guard tracking else { return .identity }
        return LoomGlassStretch(loom_glass_touch_stretch(Double(size.width), Double(size.height), Double(delta.x), Double(delta.y), lift))
    }

    static let barLiftDuration = 0.45

    static func barLift(height: Double) -> Double { 16 - 12 * min(1, max(0, (height - 44) / 116)) }

    static func barStretch(size: CGSize, start: CGPoint, point: CGPoint) -> LoomGlassStretch {
        LoomGlassStretch(loom_glass_bar_stretch(Double(size.width), Double(size.height), Double(start.x), Double(start.y), Double(point.x), Double(point.y)))
    }

    public static func glow(size: CGSize) -> MetalGlassPress {
        var glow = MetalGlassPress(width: Double(size.width), height: Double(size.height))
        glow.pressedScale = 1
        return glow
    }

    public static func barGlow(height: Double) -> MetalGlassPress {
        let p = min(1, max(0, (height - 44) / 116))
        var glow = MetalGlassPress(pressedScale: 1, glowLevel: 0.3 - 0.1 * p, bigGlowLevel: 1 - p)
        glow.glowBaseSize = 1.5 * height
        glow.glowIsWhite = true
        glow.dragGlowDistance = 50
        return glow
    }
}

public struct LoomGlassStretch: Equatable {
    public var scaleX: Double
    public var scaleY: Double
    public var tx: Double
    public var ty: Double

    public init(scaleX: Double, scaleY: Double, tx: Double, ty: Double) { (self.scaleX, self.scaleY, self.tx, self.ty) = (scaleX, scaleY, tx, ty) }

    init(_ pull: LoomGlassTouchStretch) { self.init(scaleX: pull.scaleX, scaleY: pull.scaleY, tx: pull.tx, ty: pull.ty) }

    public static let identity = LoomGlassStretch(scaleX: 1, scaleY: 1, tx: 0, ty: 0)

    public var transform: LoomTransform3D {
        var transform = LoomTransform3D.identity
        (transform.m11, transform.m22, transform.m41, transform.m42) = (CGFloat(scaleX), CGFloat(scaleY), CGFloat(tx), CGFloat(ty))
        return transform
    }
}

public struct LoomGlassPressSpringParameters: Equatable {
    public let mass: CGFloat
    public let stiffness: CGFloat
    public let damping: CGFloat

    public init(mass: CGFloat, stiffness: CGFloat, damping: CGFloat) { (self.mass, self.stiffness, self.damping) = (mass, stiffness, damping) }

    public static let liftOn = Self(mass: 1.36, stiffness: 568, damping: 39.7)
    public static let liftOff = Self(mass: 2, stiffness: 460, damping: 21.8)
    public static let barLiftOn = Self(mass: 1, stiffness: 411, damping: 25.5)
    public static let barLiftOff = Self(mass: 1, stiffness: 311.5, damping: 21.4)

    public var curve: LoomCurve {
        let mass = Double(mass), stiffness = Double(stiffness), damping = Double(damping)
        return LoomCurve(kind: .spring(mass: mass, stiffness: stiffness, damping: damping), duration: LoomCurve.settling(mass: mass, stiffness: stiffness, damping: damping), delay: 0)
    }
}
