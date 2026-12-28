import LoomCore
import LoomSIMD
import LoomUI

extension LoomAudioListener {
    init(eye: F3, target: F3) {
        let way = target - eye
        let length = simd_length(way)
        let forward = length > 1e-5 ? way / length : F3(0, 0, -1)
        self.init(position: eye, forward: forward, up: abs(forward.y) > 0.999 ? F3(0, 0, -1) : F3(0, 1, 0))
    }
}

protocol SceneSpatialSource3D: LoomSpatialAudioSource {
    var core: SceneRuntime3D { get }
}

extension SceneSpatialSource3D {
    public var spatialIs3D: Bool { true }

    public var spatialPaused: Bool {
        if let container = core.container, case let .record(r) = container.style.scene3d, let p = r["paused"] {
            return p.isTruthy
        }
        return core.config.paused
    }

    public func spatialContains(_ element: Element) -> Bool { core.scene.existing(element) != nil }

    public func spatialPosition(of element: Element) -> SIMD3<Float>? { core.scene.existing(element)?.worldPosition }
}

extension SceneDriver3D: SceneSpatialSource3D {
    public func spatialPosition(of element: Element) -> SIMD3<Float>? {
        updateWorld()
        return core.scene.existing(element)?.worldPosition
    }

    public func spatialListener() -> LoomAudioListener? {
        updateWorld()
        if let looked { return LoomAudioListener(eye: looked.eye, target: looked.target) }
        guard !camera.follow.isEmpty else { return LoomAudioListener(eye: camera.position, target: camera.target) }
        let hero = scene.node(camera.follow)?.worldPosition ?? camera.target
        return LoomAudioListener(eye: hero + camera.offset, target: hero + camera.target)
    }
}
