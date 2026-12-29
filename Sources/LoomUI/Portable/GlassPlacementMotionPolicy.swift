import Foundation
import LoomCore

struct LoomGlassPlacementInterval {
    let start: Double
    let duration: Double
    private let installed: Double?
    private let beginTime: Double

    init?(now: Double, localNow: Double, installed: Double?, justInstalled: Bool, beginTime: Double,
          offset: Double, child: (begin: Double, offset: Double)?, duration: Double,
          spring: (mass: Double, stiffness: Double)?, localTime: (Double) -> Double) {
        self.installed = installed
        self.beginTime = beginTime
        let attachedAt = justInstalled ? nil : installed
        let outerStart = beginTime != 0 ? beginTime : attachedAt.map(localTime) ?? localNow
        let childStart = child.map { $0.begin - $0.offset } ?? 0
        start = now + (outerStart - offset + childStart - localNow)
        self.duration = spring.map { LoomGlassPlacementCurve.springDuration(mass: $0.mass, stiffness: $0.stiffness) } ?? duration
        guard start.isFinite, self.duration.isFinite, self.duration > 0, start + self.duration > now else { return nil }
    }

    func matches(installed: @autoclosure () -> Double?, beginTime: Double) -> Bool {
        if let stamp = self.installed { return installed() == stamp }
        return self.beginTime == beginTime
    }

    func remaining(at now: Double) -> (duration: Double, progress: Double)? {
        let elapsed = max(0, now - start)
        guard elapsed < duration else { return nil }
        return (duration - elapsed, elapsed / duration)
    }
}

extension LoomGlassPlacementFrame {
    mutating func sample(path: String?, point: @autoclosure () -> CGPoint?, rect: @autoclosure () -> CGRect?,
                         size: @autoclosure () -> CGSize?, scalar: CGFloat?,
                         presentedPosition: @autoclosure () -> CGPoint?, presentedBounds: @autoclosure () -> CGRect?) {
        switch path {
        case "position": position = point() ?? presentedPosition() ?? position
        case "position.x": position.x = scalar ?? presentedPosition()?.x ?? position.x
        case "position.y": position.y = scalar ?? presentedPosition()?.y ?? position.y
        case "bounds": bounds = rect() ?? presentedBounds() ?? bounds
        case "bounds.size": bounds.size = size() ?? presentedBounds()?.size ?? bounds.size
        case "bounds.origin": bounds.origin = point() ?? presentedBounds()?.origin ?? bounds.origin
        case "bounds.size.width": bounds.size.width = scalar ?? presentedBounds()?.width ?? bounds.width
        case "bounds.size.height": bounds.size.height = scalar ?? presentedBounds()?.height ?? bounds.height
        case "bounds.origin.x": bounds.origin.x = scalar ?? presentedBounds()?.origin.x ?? bounds.origin.x
        case "bounds.origin.y": bounds.origin.y = scalar ?? presentedBounds()?.origin.y ?? bounds.origin.y
        default: break
        }
    }
}

enum LoomGlassPressGeometry {
    static func translation(position: CGPoint, center: CGPoint, offset: CGPoint, scaleX: CGFloat, scaleY: CGFloat) -> CGPoint {
        CGPoint(x: (scaleX - 1) * (position.x - center.x) + offset.x,
                y: (scaleY - 1) * (position.y - center.y) + offset.y)
    }
}
