import CLoomBridge
import LoomBridge
import Foundation
import LoomCore
import LoomGame
import LoomSIMD

enum P2Spec {
    static func float(_ v: Value?, _ fallback: Float, _ range: ClosedRange<Float>) -> Float {
        guard let d = v?.asDouble, d.isFinite else { return fallback }
        return min(max(Float(d), range.lowerBound), range.upperBound)
    }

    static func worldSize(_ v: Value?) -> CGSize? {
        guard let w = v?.asList, w.count == 2, let x = w[0].asDouble, let y = w[1].asDouble else { return nil }
        let size = loom_camera2d_size(x, y)
        return size.valid ? CGSize(width: size.x, height: size.y) : nil
    }
}

final class P2Camera {
    let target: String
    let fixed: V2?
    let zoom: Float
    let boundsRect: SIMD4<Float>?
    let state: LoomBridgeObject?
    var motion: LoomCameraMotion2D

    init(_ v: Value, worldSize: CGSize?, rig: inout LoomCameraRig, previous: P2Camera? = nil,
         seed: UInt64 = 0, paused: Bool = false, frame: (String) -> LoomCameraFrame2D = { _ in .init() }) {
        if case let .record(r) = v { target = r["_0"]?.asString ?? "" } else { target = "" }
        let bytes = LoomRustPacket(.record(["camera": v])).bytes
        let input = frame(target)
        let c = withExtendedLifetime(previous) {
            loom_camera2d_open(previous?.state?.id ?? 0, bytes, bytes.count, Double(worldSize?.width ?? 0), Double(worldSize?.height ?? 0), input, seed, paused)
        }
        state = try? LoomBridgeObject(c.state)
        motion = c.motion
        fixed = c.hasFixed ? V2(c.fixed.0, c.fixed.1) : nil
        zoom = c.zoom
        boundsRect = c.bounded ? SIMD4(c.bounds.0, c.bounds.1, c.bounds.2, c.bounds.3) : nil
        rig.smoothing = c.smoothing
        rig.deadZone = SIMD3(c.deadZone.0, c.deadZone.1, 0)
        rig.lookAhead = SIMD3(c.lookAhead.0, c.lookAhead.1, 0)
        rig.lookAheadSmoothing = c.leadSmoothing
        rig.shakeAmplitude = SIMD3(c.shake, c.shake, 0)
        rig.shakeDecay = c.decay
        rig.boundsMin = boundsRect.map { SIMD3($0.x, $0.y, 0) }
        rig.boundsMax = boundsRect.map { SIMD3($0.x + $0.z, $0.y + $0.w, 0) }
    }

    func viewHalf(_ size: CGSize) -> SIMD3<Float> {
        let p = loom_camera2d_measure(state?.id ?? 0, size.width, size.height, 0)
        return SIMD3(Float(p.x), Float(p.y), 0)
    }

    func snapped(_ center: CGPoint, scale: CGFloat) -> CGPoint {
        let p = loom_camera2d_measure(state?.id ?? 0, center.x, center.y, scale)
        return CGPoint(x: p.x, y: p.y)
    }

    func shake(_ amount: Float) {
        motion = loom_camera2d_shake(state?.id ?? 0, amount)
    }
}

struct P2CameraView: Equatable {
    var center: CGPoint
    var size: CGSize
    var zoom: Float

    var offset: CGPoint {
        let z = CGFloat(zoom)
        return CGPoint(x: -z * (center.x - size.width / 2), y: -z * (center.y - size.height / 2))
    }

    var contentOrigin: CGPoint {
        let z = CGFloat(zoom)
        return CGPoint(x: center.x - size.width / 2 / z, y: center.y - size.height / 2 / z)
    }

    var visible: CGRect {
        let w = size.width / CGFloat(zoom), h = size.height / CGFloat(zoom)
        return CGRect(x: center.x - w / 2, y: center.y - h / 2, width: w, height: h)
    }

    func content(_ q: CGPoint) -> CGPoint {
        let z = CGFloat(zoom)
        return CGPoint(x: center.x + (q.x - size.width / 2) / z, y: center.y + (q.y - size.height / 2) / z)
    }

    func shown(_ p: V2) -> V2 {
        let half = V2(Float(size.width), Float(size.height)) / 2
        return (p - V2(Float(center.x), Float(center.y))) * zoom + half
    }
}

extension LoomPhysicsSimulation {
    func applyCameraConfig(_ v: Value?) {
        let g = game
        guard let v, v != .null else {
            if g.camera != nil { showCamera(nil) }
            g.camera = nil
            return
        }
        let cam = P2Camera(v, worldSize: g.worldSize, rig: &g.rig, previous: g.camera, seed: config.seed, paused: config.paused) {
            cameraFrame($0)
        }
        if g.camera?.target != cam.target || g.camera?.fixed != cam.fixed { g.cameraShown = CGPoint(x: CGFloat.nan, y: CGFloat.nan) }
        g.camera = cam
    }

    func resizeCamera() {
        guard let cam = game.camera, let state = cam.state else { return }
        cam.motion = loom_camera2d_resize(state.id, cameraFrame(cam.target), config.paused)
    }

    var cameraView: P2CameraView? {
        guard let cam = game.camera, !game.cameraShown.x.isNaN else { return nil }
        return P2CameraView(center: game.cameraShown, size: containerSize, zoom: cam.zoom)
    }

    private func cameraFrame(_ target: String, moving: Bool = false) -> LoomCameraFrame2D {
        var frame = LoomCameraFrame2D()
        frame.size = (containerSize.width, containerSize.height)
        guard !target.isEmpty else { return frame }
        if let i = body(named: target) {
            let id = bodies[i].id
            let p = world.position(id) * config.scale
            frame.target = (Double(p.x), Double(p.y))
            if moving {
                let v = world.linearVelocity(id) * config.scale
                frame.velocity = (v.x, v.y)
            }
        } else if let e = host?.element(withId: target), let c = container {
            var o = CGPoint(x: e.frame.midX + e.style.offsetX, y: e.frame.midY + e.style.offsetY)
            var p = e.parent
            while let x = p, x !== c {
                o.x += x.frame.minX
                o.y += x.frame.minY
                p = x.parent
            }
            frame.target = (o.x, o.y)
        } else {
            return frame
        }
        frame.hasTarget = true
        return frame
    }

    func stepCamera(_ h: Float) {
        guard let cam = game.camera, let state = cam.state else { return }
        cam.motion = loom_camera2d_step(state.id, cameraFrame(cam.target, moving: true), h)
    }

    func applyCamera(_ alpha: Float) {
        guard let cam = game.camera, let state = cam.state, container != nil else { return }
        let input = cameraFrame(cam.motion.started ? "" : cam.target)
        let p = loom_camera2d_show(state.id, input, alpha, Double(host?.pixelsPerPoint ?? 2))
        guard p.valid else { return }
        cam.motion.started = true
        let z = CGFloat(cam.zoom)
        let snapped = CGPoint(x: p.x, y: p.y)
        guard snapped != game.cameraShown || z != game.cameraZoomShown || containerSize != game.cameraSizeShown,
              showCamera(P2CameraView(center: snapped, size: containerSize, zoom: cam.zoom)) else { return }
        game.cameraShown = snapped
        game.cameraSizeShown = containerSize
        game.cameraZoomShown = z
    }

    func shownPoint(_ p: V2) -> V2 { cameraView?.shown(p) ?? p }

    func visibleRect() -> CGRect { cameraView?.visible ?? CGRect(origin: .zero, size: containerSize) }
}
