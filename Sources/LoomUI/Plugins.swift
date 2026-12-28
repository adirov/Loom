import Foundation
import LoomCore

package protocol LoomPageScene: LoomViewPlugin {
    var usesPageScene: Bool { get }
}

package protocol LoomPage2D: LoomPageScene { var pagePhysicsEvents: [Value] { get } }
package protocol LoomPage3D: LoomPageScene {
    func sceneModel(_ name: String, _ complete: @escaping (Data?) -> Void)
}

extension LoomView {
    package func sceneCall(_ name: String, _ args: [Value], _ action: Bool) -> Value? {
        presentsPageScenes ? (rustPage?.sceneCall(name, args, action) ?? .null) : nil
    }
    package func sceneKey(_ method: String, _ event: LoomInputEvent, down: Bool) -> Bool {
        let code = Value.int(Int(event.keyCode)), up = method == "p2d.keys" && runtime.hasHandler("keyUp")
        let key = runtime.document.handlers.first { $0.name == "key" }
        if down {
            let name = Value.string(LoomPlugins.keyName(event))
            let driven = sceneCall(method, [code, name, .bool(event.isARepeat), .bool(key != nil || up)], !event.isARepeat) == .bool(true)
            guard key != nil, !event.isARepeat else { return driven }
            if handleTaking("key", [name, .bool(true)], directInput: routesShortcutKeys) || driven { return true }
            _ = sceneCall(method, [code, .bool(false)], false)
            return false
        }
        guard case let .string(name)? = sceneCall(method, [code], true) else { return false }
        if up { _ = handle("keyUp", [.string(name)]) }
        if (key?.parameters ?? 0) >= 2 { _ = handle("key", [.string(name), .bool(false)]) }
        return true
    }
    package func scenePointer(_ phase: UInt32, _ point: CGPoint) -> [Value]? { rustPage?.scenePointer(phase, point) }
    package var pageSceneTime: Double { rustPage?.sceneTime ?? 0 }
    var canPresentSceneEffects: Bool { effectBudget == nil || !runtime.document.uses(.particles, .physics, .game, .scene3d) && !runtime.document.nodes.contains { $0.kind == .particles } }
    package var presentsPageScenes: Bool { LoomRustPage.isOn && rustPage?.hasFailed != true && canPresentSceneEffects }
    public var contentLayer: LoomPluginLayer { content }

    public func shownLayer(of element: Element) -> LoomPluginLayer? { rustPage?.place(of: element) ?? element.renderObject as? LoomPluginLayer }

    func attachPlugins() {
        if !plugins.isEmpty {
            for p in plugins { p.detach(self) }
            plugins = []
            composer?.stop()
            composer = nil
            renderer.composer = nil
            renderer.pluginsMoveGlass = false
            hitTransforms = false
        }
        let document = runtime.document
        guard !LoomPlugins.factories.isEmpty || document.hasRowPins || document.hasScrollPaths else { return }
        if document.hasRowPins { plugins.append(LoomRowPins(view: self)) }
        if document.hasScrollPaths { plugins.append(LoomScrollPaths(view: self)) }
        for f in LoomPlugins.factories {
            if let p = f(self, document) { plugins.append(p) }
        }
        plugins = LoomPluginHostPlan.orderedByRenderOrder(plugins) { $0.renderOrder }
        let transformers = plugins.filter { $0.needs.contains(.transforms) }.sorted { $0.transformOrder < $1.transformOrder }
        let hitters = plugins.filter { $0.needs.contains(.hitMapping) }.sorted { $0.transformOrder < $1.transformOrder }
        guard !transformers.isEmpty || !hitters.isEmpty else { return }
        let c = LoomTransformComposer(host: self, transformers: transformers.map { LoomTransformSource($0) }, hitters: hitters.map { LoomTransformSource($0) })
        composer = c
        renderer.composer = transformers.isEmpty ? nil : c
        renderer.pluginsMoveGlass = transformers.contains { !($0 is LoomRowPins) }
        hitTransforms = !hitters.isEmpty
    }

    public func composedTransform(_ e: Element, from plugin: LoomViewPlugin, _ t: LoomPluginTransform) -> LoomPluginTransform {
        composer.map { LoomPluginTransform($0.compose(e, from: plugin, ownsPose: plugin.ownsPose, LoomTransform3D(t))) } ?? t
    }

    public func pluginMovedLayers() {
        syncNativesAfterPluginMove()
    }

    public func pluginHasHostedViews(in root: Element) -> Bool {
        let belongs: (Element) -> Bool = { LoomPluginHostPlan.belongs($0, to: root) { $0.parent } }
        return renderer.controls.values.contains(where: belongs)
            || renderer.sprites.values.contains(where: belongs)
            || renderer.scrolls.values.contains(where: belongs)
    }

    public func takeTouchedPanels3D() -> [Element] {
        guard !renderer.touchedPanels.isEmpty else { return [] }
        defer { renderer.touchedPanels.removeAll() }
        return renderer.touchedPanels
    }

    public var composesExtras: Bool {
        guard let c = composer else { return false }
        return c.tweenCount > 0 || c.transformers.count > 1
    }

    public func hasLocalTransform(_ e: Element) -> Bool {
        LoomPluginLayerPose.local(e, e.style, pose: false) != nil
    }

    public func localTransform(_ e: Element) -> LoomPluginTransform {
        LoomPluginLayerPose.local(e, e.style, pose: true) ?? LoomPluginLayerPose.identity
    }

    public func refreshTransform(_ e: Element) {
        let t = composer?.transform(e, e.style, curve: nil).map { LoomPluginTransform($0) } ?? localTransform(e)
        LoomView.notePose(e, !LoomPluginLayerPose.isIdentity(t))
        LoomPluginLayerPose.apply(t, to: e.renderObject)
    }
}

extension LoomPluginLayerPose {
    static func local(_ e: Element, _ s: ElementStyle, pose: Bool) -> CATransform3D? {
        guard e.hasExtendedStyle || s.flipsForRightToLeft else { return nil }
        let r3 = s.rotation3D, tm = s.transform
        var rotation3D: CATransform3D?
        if case .null = r3 {} else { rotation3D = LoomRotation3D(r3).map { CATransform3D($0.transform) } }
        var matrix: CATransform3D?
        if case .null = tm {} else if e.kind != .scene3D { matrix = CATransform3D(loom: tm) }
        let offsetX = pose ? s.offsetX : 0, offsetY = pose ? s.offsetY : 0, rotation = pose ? s.rotation : 0
        let sx = s.flipsForRightToLeft ? -(s.scale * s.scaleX) : s.scale * s.scaleX, sy = s.scale * s.scaleY
        let pointer = s.pointerTransform == .null ? nil : (e.renderObject as? LoomLayer)?.surface?.pointer?.transform
        guard pointer != nil || offsetX != 0 || offsetY != 0 || sx != 1 || sy != 1 || rotation != 0 || rotation3D != nil || matrix != nil else { return nil }
        var t = identity
        if offsetX != 0 || offsetY != 0 { t = CATransform3DTranslate(t, offsetX, offsetY, 0) }
        if sx != 1 || sy != 1 { t = CATransform3DScale(t, sx, sy, 1) }
        if rotation != 0 { t = CATransform3DRotate(t, rotation * .pi / 180, 0, 0, 1) }
        if let r = rotation3D { t = CATransform3DConcat(r, t) }
        if let m = matrix { t = CATransform3DConcat(m, t) }
        return pointer.map { CATransform3DConcat(CATransform3D($0), t) } ?? t
    }
}

extension LoomTransformSource {
    init(_ plugin: LoomViewPlugin) {
        self.init(plugin: plugin, ownsPose: { plugin.ownsPose },
                  transform: { plugin.transform(for: $0).map { LoomTransform3D($0) } },
                  hitTransform: { plugin.hitTransform(for: $0).map { LoomTransform3D($0) } },
                  contentTransform: { plugin.contentTransform(for: $0) })
    }
}

extension LoomView: LoomTransformHost {
    static func localTransform(_ e: Element, _ s: ElementStyle, pose: Bool) -> LoomTransform3D? {
        LoomPluginLayerPose.local(e, s, pose: pose).map { LoomTransform3D($0) }
    }

    func setTransform(_ transform: LoomTransform3D, of e: Element) {
        LoomPluginLayerPose.apply(LoomPluginTransform(transform), to: e.renderObject)
    }
}

extension LoomView: LoomHitPoseHost {
    static func localPose(_ e: Element) -> LoomTransform3D? {
        LoomPluginLayerPose.local(e, e.style, pose: true).map(LoomTransform3D.init)
    }

    func pluginPose(_ e: Element) -> LoomTransform3D? { hitTransforms ? composer?.hitTransform(e) : nil }
    func pluginContentPose(_ e: Element) -> CGAffineTransform? { hitTransforms ? composer?.contentTransform(e) : nil }
    func hasMovedChild(_ e: Element) -> Bool { hitTransforms || e.hitFlags & LoomView.hitMovedChild != 0 }
}

public extension LoomLetters {
    func setTransform(_ i: Int, _ t: LoomPluginTransform) {
        layers[i].transform = t
    }

    func setTransform(_ i: Int, _ t: LoomTransform3D) {
        setTransform(i, LoomPluginTransform(t))
    }
}
