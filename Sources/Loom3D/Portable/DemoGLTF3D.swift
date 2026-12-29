import CLoomBridge
import Foundation
import LoomBridge

public enum DemoGLTF3D {
    public static let name = "robot.glb"
    public static let clipNames = ["idle", "walk", "run", "wave", "dance", "jump"]

    public static func glb() -> Data { Data((try? loom_pose_robot(true).bytes()) ?? []) }
    public static func gltf() -> Data { Data((try? loom_pose_robot(false).bytes()) ?? []) }
}
