import Foundation
import LoomCore
import LoomCoreAnimationCA
import LoomGeometry

extension Renderer: LoomSurfaceHost, LoomTextLayerHost, LoomImageLayerHost, LoomTransitionHost, LoomPlaybackHost, LoomPointerLayerHost, LoomRowLayerHost {
    func detachRestingRow(_ row: Element) { detach(row) }
    func didDrawLiveText() { counters.liveTextDrawn &+= 1 }

    func applySurface(_ l: LoomLayer, _ e: Element) {
        let s = e.style
        let anchor = s.transformAnchor
        if l.modelAnchorPoint != anchor { l.anchorPoint = anchor }
        if s.blend != (l.surface?.blend ?? "") {
            switch LoomBlendMode.filter(s.blend) {
            case let .named(key): l.compositingFilter = key
            case let .filter(key): l.compositingFilter = LoomBackdropFilter.blend(named: key)
            case nil: l.compositingFilter = nil
            }
            let surface = l.surfaceIfNeeded()
            surface.blend = s.blend
            if surface.isEmpty { l.surface = nil }
            if !s.blend.isEmpty, let host = l.superlayer { LoomSurfaceValues.blendThrough(host) }
        }
        if s.sampling != (l.surface?.sampling ?? "") {
            LoomSurfaceValues.applySampling(s.sampling, to: l)
            if let hosted = l.hosted?.layer { LoomSurfaceValues.applySampling(s.sampling, to: hosted) }
            let surface = l.surfaceIfNeeded()
            surface.sampling = s.sampling
            if surface.isEmpty { l.surface = nil }
        }
        if s.alphaMorphology != .null || l.surface?.morphology != nil { applyMorphology(l, s) }
        if s.pointerTransform != .null || l.surface?.pointer != nil { bindPointer(l, e) }
        e.withStyle { applyBackdropSurface(l, LoomBackdropStyle($0), element: e) }
        applyTiming(l, s)
        applyReplicator(l, e)
        applyScene(l, e)
        let emits = !restingRows.isOn && (s.particles != .null || e.kind == .particles) && (effectBudget != nil || !LoomParticles.usesSpriteKit(e))
        applyEmitter(l, e, hosted: emits)
    }

    private func applyTiming(_ l: LoomLayer, _ s: ElementStyle) {
        if let scrub = s.scrub, let k = l.keyframes ?? s.keyframes {
            if l.speed != 0 { l.speed = 0 }
            let t = CFTimeInterval(max(0, min(1, scrub))) * k.duration
            if l.timeOffset != t { l.timeOffset = t }
        } else {
            let speed = Float(max(0, min(s.speed, 100)))
            if l.speed != speed { l.speed = speed }
            if l.timeOffset != CFTimeInterval(s.timeOffset) { l.timeOffset = CFTimeInterval(s.timeOffset) }
        }
        let begin = s.beginTime
        if begin != (l.surface?.beginTime ?? 0) {
            l.surfaceIfNeeded().beginTime = begin
            l.beginTime = begin > 0 ? CACurrentMediaTime() + CFTimeInterval(min(Double(begin), limits.duration)) : 0
        }
    }

    private func applyReplicator(_ l: LoomLayer, _ e: Element) {
        let v = e.style.replicate
        guard let copies = LoomReplicas(v, limit: limits.replicas) else {
            if let r = l.surface?.replicator {
                r.retireFromSuperlayer()
                l.surface?.replicator = nil
                l.surface?.hostChanged = true
            }
            return
        }
        let surface = l.surfaceIfNeeded()
        let r: LoomReplicatorLayer
        if let existing = surface.replicator {
            r = existing
        } else {
            r = LoomReplicatorLayer()
            r.contentsScale = scale
            l.addSublayer(r)
            surface.replicator = r
            surface.hostChanged = true
        }
        r.frame = l.bounds
        r.instanceCount = copies.count
        var t = CATransform3DIdentity
        if copies.x != 0 || copies.y != 0 { t = CATransform3DTranslate(t, copies.x, copies.y, 0) }
        if copies.rotation != 0 { t = CATransform3DRotate(t, copies.rotation, 0, 0, 1) }
        if copies.scale != 1 { t = CATransform3DScale(t, copies.scale, copies.scale, 1) }
        r.instanceTransform = t
        r.instanceDelay = copies.delay
        r.instanceAlphaOffset = Float(copies.opacityStep)
    }

    private func applyScene(_ l: LoomLayer, _ e: Element) {
        guard e.kind == .scene3D, e.style.scene3d == .null else { return }
        let surface = l.surfaceIfNeeded()
        let scene: LoomTransformLayer
        if let existing = surface.scene {
            scene = existing
        } else {
            scene = LoomTransformLayer()
            l.addSublayer(scene)
            surface.scene = scene
            surface.hostChanged = true
        }
        scene.frame = l.bounds
        let perspective = LoomSurfaceValues.number(e.style.transform, "perspective", default: 800)
        var t = CATransform3DIdentity
        if perspective > 0 { t.m34 = -1 / perspective }
        l.sublayerTransform = t
    }

    func maskHost(_ l: LoomLayer) -> CALayer {
        let surface = l.surfaceIfNeeded()
        let host = surface.maskHost ?? LoomMaskHostLayer()
        surface.maskHost = host
        LoomCaptureMask.install(host, on: l)
        return host
    }

    func resetSurface(_ l: LoomLayer) {
        if let s = l.surface {
            if s.pointer != nil { unbindPointer(l) }
            if !s.sampling.isEmpty {
                LoomSurfaceValues.applySampling("", to: l)
                if let hosted = l.hosted?.layer { LoomSurfaceValues.applySampling("", to: hosted) }
            }
            s.replicator?.retireFromSuperlayer()
            s.scene?.retireFromSuperlayer()
            s.emitter?.retireFromSuperlayer()
            if let g = s.glass { recycleGlass(g) }
            if let h = s.hostedGlass { recycleHostedGlass(h) }
            if let m = s.metalGlass { recycleMetalGlass(m, from: l) }
            if let m = s.metalGlassGroup { recycleMetalGlassGroup(m, from: l) }
            s.baked?.removeFromSuperlayer()
            if let g = s.glassGroup { recycleGlassGroup(g) }
            if let m = s.material { recycleMaterial(m) }
            if s.morphology != nil { l.shouldRasterize = false }
            s.variableBlur?.layer.removeFromSuperlayer()
            removeDisplacement(l)
            l.surface = nil
        }
        let center = CGPoint(x: 0.5, y: 0.5)
        if l.modelAnchorPoint != center { l.anchorPoint = center }
        if l.modelHasCompositingFilter { l.compositingFilter = nil }
        if l.modelHasBackgroundFilters { l.backgroundFilters = nil }
        if l.speed != 1 { l.speed = 1 }
        if l.timeOffset != 0 { l.timeOffset = 0 }
        if l.beginTime != 0 { l.beginTime = 0 }
        if l.modelHasSublayerTransform { l.sublayerTransform = CATransform3DIdentity }
    }
}

extension Renderer {
    static let cubeSettleCurve = CAMediaTimingFunction(name: .easeInEaseOut)
    static let cubeFadeCurve = CAMediaTimingFunction(name: .easeOut)

    func applyCube(_ e: Element, _ l: LoomLayer) {
        let id = ObjectIdentifier(l)
        let previous = cubes[id]
        guard let state = LoomCubeState(e.style.cube) else {
            if previous != nil {
                endCube(l)
                for element in LoomCubeGeometry.faces(of: e) {
                    guard let face = element.renderObject as? LoomLayer else { continue }
                    face.transform = CATransform3DIdentity
                    face.opacity = Float(element.style.opacity)
                    face.isDoubleSided = !element.style.hidesBackface
                }
            }
            return
        }
        let half = (state.box?.width ?? l.bounds.width) / 2
        let offset = LoomCubeGeometry.boxOffset(state, center: CGPoint(x: l.bounds.midX, y: l.bounds.midY))
        let settling = state.shouldSettle(from: previous)
        let sublayer = CATransform3D(LoomCubeGeometry.pivoted(LoomCubeGeometry.sublayerTransform(progress: state.progress, direction: state.direction, half: half), dx: offset.dx, dy: offset.dy))
        if !CATransform3DEqualToTransform(l.sublayerTransform, sublayer) { l.sublayerTransform = sublayer }
        if settling {
            let from = previous ?? 0
            cubeSettles[id] = from
            let start = CATransform3D(LoomCubeGeometry.pivoted(LoomCubeGeometry.sublayerTransform(progress: from, direction: state.direction, half: half), dx: offset.dx, dy: offset.dy))
            let settle = CABasicAnimation("sublayerTransform", from: NSValue(caTransform3D: start), to: NSValue(caTransform3D: sublayer), seconds: 0.25, curve: Renderer.cubeSettleCurve)
            l.add(settle, forKey: "cube")
        } else if !state.settle {
            l.removeAnimation(forKey: "cube")
        }
        cubes[id] = state.progress
        for (i, c) in LoomCubeGeometry.faces(of: e).enumerated() {
            if let face = c.renderObject as? LoomLayer { applyCubeFace(index: i, face, state, animated: settling, from: previous) }
        }
    }

    func endCube(_ l: LoomLayer) {
        cubes[ObjectIdentifier(l)] = nil
        l.removeAnimation(forKey: "cube")
        l.sublayerTransform = CATransform3DIdentity
    }

    func applyCubeFace(_ e: Element, _ l: LoomLayer) {
        guard let (p, i) = LoomCubeGeometry.face(of: e), let state = LoomCubeState(p.style.cube) else { return }
        applyCubeFace(index: i, l, state, animated: false, from: nil)
    }

    private func applyCubeFace(index: Int, _ l: LoomLayer, _ state: LoomCubeState, animated: Bool, from previous: CGFloat?) {
        if l.isDoubleSided { l.isDoubleSided = false }
        let offset = LoomCubeGeometry.boxOffset(state, center: l.position)
        let t = CATransform3D(LoomCubeGeometry.pivoted(LoomCubeGeometry.faceTransform(index: index, width: state.box?.width ?? l.bounds.width, direction: state.direction), dx: offset.dx, dy: offset.dy))
        let opacity = state.faceOpacity(index, at: state.progress)
        if !CATransform3DEqualToTransform(l.transform, t) { l.transform = t }
        let from = previous.map { state.faceOpacity(index, at: $0) } ?? opacity
        if l.modelOpacity != opacity { l.opacity = opacity }
        if animated, from != opacity {
            let fade = CABasicAnimation("opacity", from: from, to: opacity, seconds: 0.25, curve: Renderer.cubeFadeCurve)
            l.add(fade, forKey: "cubeFade")
        }
    }
}
