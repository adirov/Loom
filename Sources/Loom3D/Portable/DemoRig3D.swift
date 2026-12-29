import LoomModelPayload

public enum DemoRig3D {
    public static let walkSpeed: Float = 1.2
    public static let jogSpeed: Float = 2.8
    public static let walkDuration: Float = 0.9
    public static let jogDuration: Float = 0.6
    public static let ankleHeight: Float = 0.08

    public static func payload() -> ModelPreviewPayload { .demo(rig: true) }

    public static func register(named name: String = "rig.glb") {
        ModelLibrary.register(name: name, payload: payload())
    }
}
