import CLoomBridge
import Foundation
import LoomCore
import LoomGeometry

protocol LoomGlassNeighbor: AnyObject {
    associatedtype Related
    var superlayer: Related? { get }
    var sublayers: [Related]? { get }
    var bounds: CGRect { get }
    var isHidden: Bool { get }
    var opacity: Float { get }
    var masksToBounds: Bool { get }
    var borderWidth: CGFloat { get }
    var shadowOpacity: Float { get }
    var isLoomLayer: Bool { get }
    var hasGlassMask: Bool { get }
    var hasGlassContents: Bool { get }
    var glassBackgroundAlpha: CGFloat { get }
    var onlyShiftsGlass: Bool { get }
    var animatesGlass: Bool { get }
    func convert(_ rect: CGRect, to layer: Related?) -> CGRect
}

extension LoomTransform3D {
    var onlyTranslates: Bool {
        m11 == 1 && m12 == 0 && m13 == 0 && m14 == 0 && m21 == 0 && m22 == 1 && m23 == 0 && m24 == 0
            && m31 == 0 && m32 == 0 && m33 == 1 && m34 == 0 && m43 == 0 && m44 == 1
    }
}

enum LoomGlassGroupSearch {
    static func canShare(_ e: Element, clips: Bool) -> Bool {
        if clips || LoomGlassTouchPlan.isInteractive(e) { return false }
        if case .record = e.style.mask { return false }
        return true
    }

    static func nearest<Group>(above e: Element, group: (Element) -> Group?) -> Group? {
        for (depth, x) in sequence(first: e, next: \.parent).dropFirst().enumerated() {
            let step = loom_glass_group_ancestor(depth, Double(x.style.glassGroup), LoomGlassTouchPlan.isInteractive(x))
            if step.candidate, let found = group(x) { return found }
            if !step.ascend { return nil }
        }
        return nil
    }
}

struct LoomGlassSurroundings<Layer: LoomGlassNeighbor> where Layer.Related == Layer {
    let group: Layer

    func showsUnchanged(_ glass: Layer) -> Bool {
        var current: Layer? = glass
        while let layer = current, layer !== group {
            if layer.isHidden || layer.opacity < 1 || layer.hasGlassMask || (layer !== glass && layer.masksToBounds)
                || !layer.onlyShiftsGlass || layer.animatesGlass { return false }
            current = layer.superlayer
        }
        return current === group
    }

    func isCovered(_ glass: Layer, frame: CGRect, hosts: Set<ObjectIdentifier>, members: Set<ObjectIdentifier>) -> Bool {
        let target = LoomGlassFieldRect(frame)
        func search(_ layers: [Layer]?) -> Bool? {
            for layer in layers ?? [] {
                if layer === glass { return false }
                let id = ObjectIdentifier(layer)
                if layer.isHidden || hosts.contains(id) { continue }
                let own = layer.convert(layer.bounds, to: group)
                let step = loom_glass_group_neighbor(LoomGlassFieldRect(own), target, layer.isLoomLayer, members.contains(id))
                if step.covered || (step.checkPaint && draws(layer)) { return true }
                guard step.enter || (step.checkClip && (!layer.masksToBounds || holds(glass, in: layer))) else { continue }
                if let covered = search(layer.sublayers) { return covered }
            }
            return nil
        }
        return search(group.sublayers) ?? true
    }

    private func draws(_ layer: Layer) -> Bool {
        layer.hasGlassContents || layer.borderWidth > 0 || layer.shadowOpacity > 0 || layer.glassBackgroundAlpha > 0
    }

    private func holds(_ glass: Layer, in ancestor: Layer) -> Bool {
        sequence(first: glass, next: \.superlayer).dropFirst().contains { $0 === ancestor }
    }
}
