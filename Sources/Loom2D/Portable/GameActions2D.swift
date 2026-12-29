import Foundation
import LoomCore
import LoomGame

extension LoomPhysicsSimulation {
    func performGame(_ name: String, _ args: [Value]) -> Bool {
        switch name {
        case "p2d.play":
            guard let id = args.first?.asString, let clip = args.count > 1 ? args[1].asString : nil else { return true }
            playSprite(id, clip, restart: args.count > 2 && args[2].isTruthy)
        case "p2d.cameraShake":
            game.camera?.shake(args.finiteFloat(at: 0) ?? 0.5)
        default:
            return false
        }
        startIfNeeded()
        host?.physicsPictureChanged()
        return true
    }

    func queryGame(_ name: String, _ args: [Value]) -> Value? {
        switch name {
        case "p2d.camera":
            guard game.camera != nil else { return .null }
            let r = visibleRect()
            return .record(LoomRecord(pairs: [("x", .double(Double(r.minX))), ("y", .double(Double(r.minY))), ("w", .double(Double(r.width))), ("h", .double(Double(r.height)))]))
        case "p2d.tile": return .int(0)
        case "p2d.objects": return .list([])
        default:
            return nil
        }
    }
}
