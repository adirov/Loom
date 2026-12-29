import CLoomBridge
import Foundation
import LoomBridge
import LoomModelPayload

extension ModelPreviewPayload {
    static func demo(rig: Bool) -> Self {
        guard let bytes = try? loom_pose_demo(rig).bytes(),
              let payload = try? decode(Data(bytes), limits: .standard) else {
            return Self(meshes: [], materials: [], textures: [])
        }
        return payload
    }
}

public enum DemoCharacter3D {
    public static func payload() -> ModelPreviewPayload { .demo(rig: false) }

    public static func register(named name: String = "hero.usdz") {
        ModelLibrary.register(name: name, payload: payload())
    }
}
