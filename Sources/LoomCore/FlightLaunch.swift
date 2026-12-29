import CLoomBridge
import Foundation
import LoomGeometry

private extension LoomControlRect {
    var flightFrame: CGRect { CGRect(x: x, y: y, width: width, height: height) }
}

public struct LoomFlightDrop {
    public var scale: CGFloat, duration: Double, fadeDuration: Double, spring: Bool

    public init(scale: CGFloat = 1, duration: Double = 0.15, fadeDuration: Double? = nil, spring: Bool = false) {
        (self.scale, self.spring) = (scale, spring)
        let look = loom_flight_drop(scale, duration, fadeDuration ?? duration, spring, .nan)
        (self.duration, self.fadeDuration) = (look.duration, look.fade)
    }

    public static let fade = LoomFlightDrop()

    public static func shrink(to scale: CGFloat, duration: Double, fadeDuration: Double) -> LoomFlightDrop {
        LoomFlightDrop(scale: scale, duration: duration, fadeDuration: fadeDuration, spring: true)
    }
    package struct Track: Equatable {
        package let keyPath: String, to: CGFloat, curve: LoomCurve
    }

    package var tracks: [Track] {
        let kind: LoomCurve.Kind = spring ? .spring(mass: 3, stiffness: 1000, damping: 500, springDuration: 0.5) : .timing("easeInOut")
        let fade = Track(keyPath: "opacity", to: 0, curve: LoomCurve(kind: kind, duration: fadeDuration, delay: 0))
        return !loom_flight_drop(scale, duration, fadeDuration, spring, .nan).zoom ? [fade] : [fade, Track(keyPath: "transform.scale", to: scale, curve: LoomCurve(kind: kind, duration: duration, delay: 0))]
    }

    public var span: Double { loom_flight_drop(scale, duration, fadeDuration, spring, .nan).span }

    public func look(at elapsed: Double) -> (opacity: Double, scale: Double) {
        let look = loom_flight_drop(scale, duration, fadeDuration, spring, elapsed)
        return (look.opacity, look.scale)
    }
}

public struct LoomFlightLaunch {
    public var id: String, frame: CGRect, cornerRadius: CGFloat
    public var snapshot: LoomPixelImage?, snapshotFrame: CGRect?, anchors: [String: CGPoint]
    public var parks: Bool, timeout: Double, drop: LoomFlightDrop
    public weak var conceals: LoomHostLayer?

    public init(id: String, frame: CGRect, cornerRadius: CGFloat = 0, snapshot: LoomPixelImage? = nil, snapshotFrame: CGRect? = nil,
                anchors: [String: CGPoint] = [:], parks: Bool = false, timeout: Double = 1, drop: LoomFlightDrop = .fade, conceals: LoomHostLayer? = nil) {
        (self.id, self.frame, self.cornerRadius) = (id, frame, cornerRadius)
        (self.snapshot, self.snapshotFrame, self.anchors) = (snapshot, snapshotFrame, anchors)
        (self.parks, self.timeout, self.drop, self.conceals) = (parks, timeout, drop, conceals)
    }

    public var isVisible: Bool { loom_flight_visible(.init(frame)) }
    public var wait: Double { loom_flight_wait(timeout) }
}

public struct LoomFlightTarget {
    public let hold: Double, standsIn: Bool
    private let inset: CGRect?

    package init(_ value: Value) {
        guard case let .record(fields) = value else { (hold, standsIn, inset) = (0.5, false, nil); return }
        hold = loom_flight_hold(fields["hold"]?.asDouble ?? .nan)
        standsIn = fields["standIn"]?.isTruthy == true
        let sides = fields["content"]?.asList?.map { $0.asDouble ?? .nan } ?? []
        let rect = loom_flight_inset(sides, sides.count)
        inset = rect.width == 0 ? nil : rect.flightFrame
    }

    package func content(in frame: CGRect) -> CGRect {
        loom_flight_content(.init(inset ?? .zero), .init(frame)).flightFrame
    }
    package static func crop(_ frame: CGRect, in bounds: CGRect) -> CGRect? {
        let crop = loom_flight_crop(.init(frame), .init(bounds))
        return crop.width == 0 ? nil : crop.flightFrame
    }
}

extension Element {
    public var layoutFrameInRoot: CGRect { frameInRoot(from: frame, countsPins: false) }

    package func frameInRoot(from start: CGRect, countsPins: Bool = true, pose: (Element) -> CGAffineTransform? = { _ in nil }) -> CGRect {
        var r = start
        var child = self
        while let x = child.parent {
            if countsPins, let shift = x.pinnedShift(of: child) { r.origin.y += shift }
            child = x
            if !x.kind.isTransparent {
                r.origin.x += x.frame.minX - (x.kind.isScroll ? x.scrollOffset.x : 0)
                r.origin.y += x.frame.minY - (x.kind.isScroll ? x.scrollOffset.y : 0)
                if let t = pose(x) { r = r.applying(t) }
            }
        }
        return r
    }
}
