import Foundation
import LoomCore
import LoomSIMD

struct SceneAtmosphere3D {
    var mist: Float = 0
    var clouds = F4.zero
    var cloudSpeed: F3?
    var casts: Bool { clouds.x > 0 && clouds.w > 0 }

    init(_ fields: LoomRecord? = nil) {
        guard let r = fields else { return }
        mist = Scene3DModel.float(r["mist"], 0).clamped(0...1)
        if case let .record(cr)? = r["cloudShadows"] {
            clouds = F4(Scene3DModel.float(cr["coverage"], 0.5).clamped(0...1), Scene3DModel.float(cr["scale"], 12).clamped(0.5...500),
                        Scene3DModel.float(cr["softness"], 0.5).clamped(0...1), Scene3DModel.float(cr["darkness"], 0.6).clamped(0...1))
            if let l = cr["speed"]?.asList, l.count >= 2 {
                cloudSpeed = F3(Scene3DModel.float(l[0], 0).clamped(-100...100), 0, Scene3DModel.float(l[1], 0).clamped(-100...100))
            }
        } else if r["cloudShadows"]?.isTruthy == true {
            clouds = F4(0.5, 12, 0.5, 0.6)
        }
    }
}
