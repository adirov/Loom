import Foundation
import LoomCore

extension LoomPhysicsSimulation {
    public func camera(of container: Element) -> (offset: CGPoint, zoom: CGFloat)? {
        guard container.style.physics != .null, let shown = worlds.first(where: { $0.container === container })?.cameraView else { return nil }
        let origin = shown.contentOrigin, zoom = CGFloat(shown.zoom)
        return (CGPoint(x: -origin.x * zoom, y: -origin.y * zoom), zoom)
    }
}
