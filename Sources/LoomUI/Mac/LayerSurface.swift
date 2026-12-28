import Foundation
import LoomCore
import LoomCoreAnimationCA

final class LoomReplicatorLayer: CAReplicatorLayer {
    override func action(forKey event: String) -> CAAction? { NSNull() }
}

final class LoomTransformLayer: CATransformLayer {
    override func action(forKey event: String) -> CAAction? { NSNull() }
}

final class LoomMaskHostLayer: LoomActionlessCALayer {}

final class LoomSurface {
    var replicator: LoomReplicatorLayer?
    var scene: LoomTransformLayer?
    var emitter: LoomEmitterLayer?
    var maskHost: LoomMaskHostLayer?
    var glass: LoomGlass?
    var hostedGlass: LoomHostedGlassSlot?
    var metalGlass: LoomMetalGlass?
    var metalGlassGroup: LoomMetalGlassGroup?
    var baked: CALayer?
    var glassGroup: LoomHostedGlassGroupSlot?
    var material: LoomMaterial?
    var variableBlur: LoomVariableBlur?
    var displacement: LoomBackdropDisplacement?
    var pointer: LoomPointerBinding?
    var morphology: LoomAlphaMorphology?
    var blend = ""
    var sampling = ""
    var beginTime: CGFloat = 0
    var hostChanged = false
    var childHost: CALayer? { replicator ?? scene }
    var isEmpty: Bool { replicator == nil && scene == nil && emitter == nil && maskHost == nil && glass == nil && hostedGlass == nil && metalGlass == nil && metalGlassGroup == nil && baked == nil && glassGroup == nil && material == nil && variableBlur == nil && displacement == nil && beginTime == 0 && blend.isEmpty && sampling.isEmpty && morphology == nil && pointer == nil }
}

extension LoomLayer {
    func surfaceIfNeeded() -> LoomSurface {
        if let s = surface { return s }
        let s = LoomSurface()
        surface = s
        return s
    }

    func consumeHostChange() -> Bool {
        guard let s = surface, s.hostChanged else { return false }
        s.hostChanged = false
        return true
    }
}

extension LoomSurfaceValues {
    static func dashPattern(_ v: Value) -> [NSNumber]? {
        LoomSurfaceStyle.dashPattern(v)?.map { NSNumber(value: $0) }
    }

    static func matrix(_ v: Value) -> CATransform3D? { CATransform3D(loom: v) }

    static func applySampling(_ name: String, to layer: CALayer) {
        let filters = LoomSurfaceStyle.samplingFilters(name)
        let minify = CALayerContentsFilter(rawValue: filters.minify.rawValue)
        let magnify = CALayerContentsFilter(rawValue: filters.magnify.rawValue)
        if layer.minificationFilter != minify { layer.minificationFilter = minify }
        if layer.magnificationFilter != magnify { layer.magnificationFilter = magnify }
    }

    private static let groupBlendingKey = "allowsGroupBlending"
    private static let hasGroupBlending = CALayer.instancesRespond(to: NSSelectorFromString("setAllowsGroupBlending:"))

    static func blendThrough(_ host: CALayer) {
        guard hasGroupBlending, (host.value(forKey: groupBlendingKey) as? Bool) != false else { return }
        host.setValue(false, forKey: groupBlendingKey)
    }

    static func lineCap(_ s: String) -> CAShapeLayerLineCap { LoomStrokeCap(named: s).layerCap }
    static func lineJoin(_ s: String) -> CAShapeLayerLineJoin { LoomStrokeJoin(named: s).layerJoin }

    static func elementCount(_ path: CGPath?) -> Int {
        var n = 0
        path?.applyWithBlock { _ in n += 1 }
        return n
    }
}

extension LoomLayerOrder {
    static func reaches(_ l: CALayer, _ top: CALayer) -> Bool { l === top || l.isDescendant(of: top) }

    static func topLayers(_ e: Element) -> [CALayer] {
        var out: [CALayer] = []
        func visit(_ x: Element) {
            if let l = x.renderObject as? CALayer { out.append(l) }
            else { for c in x.children { visit(c) } }
        }
        visit(e)
        return out
    }

    static func isUnderlay(_ l: CALayer) -> Bool {
        l is LoomGradientLayer || l is LoomWallpaperLayer || l is LoomPathLayer || l is LoomBoxFillLayer || l is LoomGlassLayer || l is LoomGlassHostLayer || l is LoomBakedGlassLayer || l is LoomMaterialLayer || l is LoomGroupBand || l is LoomRippleLayer || (l.superlayer as? LoomLayer)?.surface?.hostedGlass?.layer === l
    }
}
