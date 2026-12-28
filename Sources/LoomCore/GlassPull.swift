import Foundation
import LoomGeometry

public enum LoomGlassPressMotion: Equatable {
    case immediate, liftOn, liftOff

    public init(animated: Bool, tracking: Bool) { self = animated ? (tracking ? .liftOn : .liftOff) : .immediate }

    public var timing: LoomCurve? {
        guard self != .immediate else { return nil }
        return self == .liftOn ? Self.liftOnTiming : Self.liftOffTiming
    }

    private static let liftOnTiming = LoomGlassPressSpringParameters.liftOn.curve
    private static let liftOffTiming = LoomGlassPressSpringParameters.liftOff.curve
}

public final class LoomGlassPull {
    public typealias Press = (Element, LoomTransform3D?, LoomGlassPressMotion) -> Bool

    public private(set) weak var element: Element?
    private let update: (CGPoint?, Bool) -> Bool

    public convenience init?(on element: Element, at start: CGPoint, press: @escaping Press) {
        self.init(at: start, size: { [weak element] in element?.frame.size }) { [weak element] transform, motion in
            element.map { press($0, transform, motion) } ?? false
        }
        self.element = element
    }

    package convenience init?(at start: CGPoint, size: @escaping () -> CGSize?, press: @escaping (LoomTransform3D?, LoomGlassPressMotion) -> Bool) {
        self.init(element: nil, start: start) { point, animated in
            guard let size = size() else { return false }
            let stretch = point.map { LoomGlassTouchPlan.stretch(size: size, tracking: true, delta: LoomGlassTouchPlan.delta(from: start, to: $0, tracking: true)) }
            return press(stretch?.transform, LoomGlassPressMotion(animated: animated, tracking: point != nil))
        }
    }

    package init?(element: Element?, start: CGPoint, update: @escaping (CGPoint?, Bool) -> Bool) {
        (self.element, self.update) = (element, update)
        guard update(start, true) else { return nil }
    }

    public func drag(to point: CGPoint) { _ = update(point, false) }
    public func end(animated: Bool) { _ = update(nil, animated) }
}
