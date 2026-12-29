import Foundation
import LoomCore
import LoomCoreAnimationCA
import LoomGeometry
import LoomNavigation

final class LoomLensRuntime {
    static let shared = LoomLensRuntime()

    static var portalType: CALayer.Type? {
        guard #available(macOS 26.0, *), LoomGlassTemplates.available else { return nil }
        return validatedPortalType
    }

    private static let validatedPortalType: CALayer.Type? = {
        guard let type = NSClassFromString("CAPortalLayer") as? CALayer.Type,
              supports(type, setters: ["sourceLayer": "@", "hidesSourceLayer": "B", "matchesPosition": "B", "matchesTransform": "B"]) else { return nil }
        return type
    }()

    private let layerTypes: [String: CALayer.Type]
    private let effectTypes: [String: NSObject.Type]
    private let filterClass: NSObjectProtocol
    private let filterSelector = NSSelectorFromString("filterWithName:")

    private init?() {
        guard let portalType = Self.portalType else { return nil }
        var layerTypes: [String: CALayer.Type] = ["CAPortalLayer": portalType]
        var effectTypes: [String: NSObject.Type] = [:]
        for name in ["CABackdropLayer", "CASDFLayer", "CASDFElementLayer"] {
            guard let type = NSClassFromString(name) as? CALayer.Type else { return nil }
            layerTypes[name] = type
        }
        for name in ["CASDFOutputEffect", "CASDFGlassDisplacementEffect", "CASDFKeyFillHighlightEffect"] {
            guard let type = NSClassFromString(name) as? NSObject.Type else { return nil }
            effectTypes[name] = type
        }
        guard let filterType = NSClassFromString("CAFilter"),
              let filterClass = filterType as AnyObject as? NSObjectProtocol,
              let factory = class_getClassMethod(filterType, filterSelector),
              Self.matches(factory, result: "@", arguments: ["@"]),
              Self.supports(filterType, setters: ["name": "@"]),
              Self.supports(layerTypes["CABackdropLayer"]!, setters: ["scale": "d"]),
              Self.supports(layerTypes["CASDFLayer"]!, setters: ["effect": "@", "smoothness": "d"]),
              Self.supports(layerTypes["CASDFElementLayer"]!, setters: ["mode": "@", "operation": "@"]),
              Self.supports(effectTypes["CASDFOutputEffect"]!, setters: ["minimum": "d", "maximum": "d"]),
              Self.supports(effectTypes["CASDFGlassDisplacementEffect"]!, setters: ["height": "d", "curvature": "d", "angle": "d", "maskOffset": "d"]),
              Self.supports(effectTypes["CASDFKeyFillHighlightEffect"]!, setters: [
                "keyColor": "^{CGColor", "fillColor": "^{CGColor", "keyHeight": "d", "fillHeight": "d",
                "keyAngle": "d", "fillAngle": "d", "keySpread": "d", "fillSpread": "d",
                "keyAmount": "d", "fillAmount": "d", "curvature": "d",
              ]) else {
            return nil
        }
        self.layerTypes = layerTypes
        self.effectTypes = effectTypes
        self.filterClass = filterClass
        guard makeFilter("glassBackground", inputs: LoomGlassLensFilterConfiguration.requiredBackgroundInputs) != nil,
              makeFilter("glassForeground", inputs: LoomGlassLensFilterConfiguration.foregroundInputs) != nil,
              makeFilter("gaussianBlur", inputs: ["inputRadius", "inputNormalizeEdges"]) != nil,
              makeFilter("colorMatrix", inputs: ["inputColorMatrix", "inputPremultipliedValues"]) != nil,
              makeFilter("vibrantColorMatrix", inputs: ["inputColorMatrix", "inputClamp"]) != nil,
              makeFilter("displacementMap", inputs: ["inputAmount", "inputSourceSublayerName"]) != nil else {
            return nil
        }
    }

    static func hasSetter(_ object: NSObject, key: String) -> Bool {
        object.responds(to: NSSelectorFromString(LoomLensLayoutPlan.setterSelectorName(for: key)))
    }

    private static func supports(_ type: AnyClass, setters: [String: String]) -> Bool {
        for (key, argument) in setters {
            let selector = NSSelectorFromString(LoomLensLayoutPlan.setterSelectorName(for: key))
            guard let method = class_getInstanceMethod(type, selector), matches(method, result: "v", arguments: [argument]) else { return false }
        }
        return true
    }

    private static func matches(_ method: Method, result: String, arguments: [String]) -> Bool {
        guard method_getNumberOfArguments(method) == arguments.count + 2 else { return false }
        let returnType = method_copyReturnType(method)
        defer { free(returnType) }
        guard String(cString: returnType).hasPrefix(result) else { return false }
        for (index, expected) in arguments.enumerated() {
            guard let argument = method_copyArgumentType(method, UInt32(index + 2)) else { return false }
            let actual = String(cString: argument)
            free(argument)
            guard actual.hasPrefix(expected) else { return false }
        }
        return true
    }

    func layer(_ name: String) -> CALayer {
        let layer = layerTypes[name]!.init()
        layer.anchorPoint = .zero
        layer.masksToBounds = false
        return layer
    }

    func effect(_ name: String) -> NSObject {
        effectTypes[name]!.init()
    }

    func makeFilter(_ name: String, inputs: Set<String>) -> NSObject? {
        guard let filter = filterClass.perform(filterSelector, with: name)?.takeUnretainedValue() as? NSObject,
              filter.responds(to: NSSelectorFromString("inputKeys")),
              let keys = filter.value(forKey: "inputKeys") as? [String], inputs.isSubset(of: Set(keys)) else {
            return nil
        }
        return filter
    }

}

typealias LoomLensAnimation = LoomGlassLensAnimation

public enum LoomControlLens {
    public static var enabled: () -> Bool = { !LoomView.input.reducesTransparency }
}

final class LoomLensRestingBackdrop {
    let layer = CALayer()
    private let backdrop: CALayer
    private let tint = CALayer()
    private var look: Look?

    private struct Look: Equatable {
        let frame: CGRect
        let opacity: CGFloat
        let blurRadius: CGFloat
        let tint: CGColor?
        let scale: CGFloat
    }

    init?(runtime: LoomLensRuntime) {
        guard let blur = runtime.makeFilter("gaussianBlur", inputs: ["inputRadius", "inputNormalizeEdges"]) else { return nil }
        blur.setValue("lensRestingBlur", forKey: "name")
        blur.setValue(true, forKey: "inputNormalizeEdges")
        backdrop = runtime.layer("CABackdropLayer")
        backdrop.filters = [blur]
        layer.name = "lensRestingBackground"
        layer.anchorPoint = .zero
        layer.masksToBounds = true
        tint.anchorPoint = .zero
        layer.addSublayer(backdrop)
        layer.addSublayer(tint)
    }

    func update(frame: CGRect, opacity: CGFloat, blurRadius: CGFloat, tintColor: CGColor?, scale: CGFloat, animation: LoomLensAnimation) {
        let next = Look(frame: frame, opacity: opacity, blurRadius: blurRadius, tint: tintColor, scale: scale)
        if next == look, [layer, backdrop, tint].allSatisfy({ $0.animationKeys() == nil }) { return }
        let bounds = LoomLensLayoutPlan.restingChildBounds(for: frame)
        animation.frame(layer, frame)
        animation.update(layer, key: "cornerRadius", value: LoomLensLayoutPlan.restingCornerRadius(for: frame))
        animation.update(layer, key: "opacity", value: Float(opacity))
        for child in [backdrop, tint] {
            animation.frame(child, bounds)
            child.contentsScale = scale
        }
        layer.contentsScale = scale
        if look?.scale != scale { backdrop.setValue(scale, forKey: "scale") }
        if look?.blurRadius != blurRadius { backdrop.setValue(blurRadius, forKeyPath: "filters.lensRestingBlur.inputRadius") }
        tint.backgroundColor = tintColor
        look = next
    }

    func remove() {
        layer.removeAllAnimations()
        layer.removeFromSuperlayer()
    }
}

final class LoomLensSurface {
    fileprivate let layers: LoomGlassLensLayerStack
    var backdrop: CALayer { layers.backdrop }
    var surface: CALayer { layers.surface }
    var unlensedContent: CALayer { layers.unlensedContent }

    private static func highlightMatrixValue() -> NSValue {
        let matrix = LoomLensLayoutPlan.highlightMatrix
        return NSValue(bytes: matrix, objCType: "{CAColorMatrix=ffffffffffffffffffff}")
    }

    init?(runtime: LoomLensRuntime) {
        guard let layers = LoomGlassLensLayerStack(
            makeLayer: runtime.layer,
            makeEffect: runtime.effect,
            makeFilter: runtime.makeFilter,
            hasSetter: LoomLensRuntime.hasSetter,
            highlightMatrix: Self.highlightMatrixValue,
            white: CGColor(red: 1, green: 1, blue: 1, alpha: 1),
            clear: CGColor(red: 0, green: 0, blue: 0, alpha: 0),
            black: CGColor(red: 0, green: 0, blue: 0, alpha: 1)
        ) else { return nil }
        self.layers = layers
    }

    func remove() {
        backdrop.removeFromSuperlayer()
        unlensedContent.removeFromSuperlayer()
        surface.removeFromSuperlayer()
    }
}

final class LoomLensLayers {
    let root = LoomLensLayers.plain()
    let content = LoomLensLayers.plain()
    private let backdropHost = LoomLensLayers.plain()
    private let contentClip = LoomLensLayers.plain()
    private let unlensed = LoomLensLayers.plain()
    private let surfaceHost = LoomLensLayers.plain()
    private let contentMask = CAShapeLayer()
    private let runtime: LoomLensRuntime?
    private var stage = LoomLensStage()
    private(set) var metal: LoomMetalLens?
    private(set) var surface: LoomLensSurface?
    private var restingBackdrop: LoomLensRestingBackdrop?
    private var cleanup: DispatchWorkItem?

    static func plain() -> CALayer {
        let l = CALayer()
        l.anchorPoint = .zero
        l.masksToBounds = false
        l.delegate = LoomActionlessDelegate.shared
        return l
    }

    static var available: Bool { LoomMetalGlass.usable || LoomLensRuntime.shared != nil }

    static func make(in host: CALayer? = nil) -> LoomLensLayers? {
        let lens = LoomMetalGlass.usable ? LoomLensLayers(runtime: nil) : LoomLensRuntime.shared.map { LoomLensLayers(runtime: $0) }
        if let lens, let host {
            host.addSublayer(lens.root)
            lens.layoutHost(host.bounds)
        }
        return lens
    }

    static func unmount(_ lens: inout LoomLensLayers?) {
        lens?.reset()
        lens?.root.removeFromSuperlayer()
        lens = nil
    }

    init(runtime: LoomLensRuntime?) {
        self.runtime = runtime
        for l in [backdropHost, contentClip, unlensed, surfaceHost] { root.addSublayer(l) }
        contentClip.addSublayer(content)
        contentMask.anchorPoint = .zero
        contentMask.fillRule = .evenOdd
        contentMask.fillColor = CGColor(red: 0, green: 0, blue: 0, alpha: 1)
    }

    deinit {
        cleanup?.cancel()
        surface?.remove()
        metal?.remove()
    }

    var hasSurface: Bool { LoomLensLayoutPlan.hasSurface(hasSurfaceObject: surface != nil, hasMetal: metal != nil, progress: stage.state?.progress ?? 0) }
    var currentFrame: CGRect? { stage.state?.frame }
    var currentProgress: CGFloat? { stage.state?.progress }

    func layoutHost(_ bounds: CGRect) {
        LoomLayerTransaction.begin(animated: false)
        root.frame = bounds
        content.frame = bounds
        contentClip.frame = bounds
        LoomLayerTransaction.commit()
    }

    func update(lensFrame: CGRect, progress rawProgress: CGFloat, backingScale: CGFloat, animation: LoomLensAnimation, restingBlurRadius: CGFloat, restingTint: CGColor?) {
        let bounds = root.bounds
        guard let next = LoomLensState(frame: lensFrame, progress: rawProgress, size: bounds.size, scale: backingScale, restingTint: restingTint, sources: []) else {
            reset()
            return
        }
        guard let change = stage.advance(to: next) else { return }
        cleanup?.cancel()
        cleanup = nil
        guard let runtime else {
            LoomLayerTransaction.begin(animated: false)
            for l in [contentClip, unlensed, content] { l.frame = bounds }
            let lens = metal ?? LoomMetalLens(in: surfaceHost)
            if metal == nil {
                metal = lens
                surfaceHost.frame = bounds
                lens.update(frame: change.openingFrame, progress: change.openingProgress, scale: next.scale, restingTint: restingTint, animation: .immediate)
            }
            lens.update(frame: next.frame, progress: next.progress, scale: next.scale, restingTint: restingTint, animation: animation)
            LoomLayerTransaction.commit()
            return
        }
        LoomLayerTransaction.begin(animated: false)
        for l in [contentClip, unlensed] { l.frame = bounds }
        let renderBounds = next.renderBounds(in: bounds, outset: LoomGlassLensLayerStack.renderOutset)
        for l in [backdropHost, surfaceHost] {
            l.frame = renderBounds
            l.bounds = renderBounds
        }
        content.frame = bounds
        contentMask.frame = bounds
        contentMask.contentsScale = next.scale
        if next.showsRestingBackdrop(blurRadius: restingBlurRadius) {
            if restingBackdrop == nil, let backdrop = LoomLensRestingBackdrop(runtime: runtime) {
                restingBackdrop = backdrop
                backdropHost.insertSublayer(backdrop.layer, at: 0)
                backdrop.update(frame: change.openingFrame, opacity: change.openingRestingOpacity, blurRadius: restingBlurRadius, tintColor: restingTint, scale: next.scale, animation: .immediate)
            }
            restingBackdrop?.update(frame: next.frame, opacity: change.restingOpacity, blurRadius: restingBlurRadius, tintColor: restingTint, scale: next.scale, animation: animation)
        } else {
            restingBackdrop?.remove()
            restingBackdrop = nil
        }
        if next.needsSurface, surface == nil, let surface = LoomLensSurface(runtime: runtime) {
            self.surface = surface
            backdropHost.addSublayer(surface.backdrop)
            unlensed.addSublayer(surface.unlensedContent)
            surfaceHost.addSublayer(surface.surface)
            surface.layers.update(frame: change.openingFrame, progress: 0, canvasSize: next.size, scale: next.scale, animation: .immediate)
            contentMask.path = maskPath(frame: change.openingFrame)
            surface.unlensedContent.mask = contentMask
        }
        if let surface {
            surface.layers.update(frame: next.frame, progress: next.progress, canvasSize: next.size, scale: next.scale, animation: animation)
            animation.update(contentMask, key: "path", value: maskPath(frame: next.frame))
        }
        LoomLayerTransaction.commit()
        switch stage.surfaceRemoval(duration: animation.duration, hasSurface: surface != nil) {
        case .keep:
            break
        case .now:
            removeSurface()
        case let .after(duration):
            let generation = stage.generation
            let cleanup = DispatchWorkItem { [weak self] in
                guard let self, self.stage.removesSurface(scheduledIn: generation) else { return }
                self.removeSurface()
            }
            self.cleanup = cleanup
            DispatchQueue.main.asyncAfter(deadline: .now() + duration, execute: cleanup)
        }
    }

    private func maskPath(frame: CGRect) -> CGPath {
        let mask = LoomLensMask(bounds: root.bounds, frame: frame)
        let path = CGMutablePath()
        path.addRect(mask.outer)
        path.addRoundedRect(in: mask.hole, cornerWidth: mask.cornerRadius, cornerHeight: mask.cornerRadius)
        return path
    }

    func reset() {
        cleanup?.cancel()
        cleanup = nil
        stage.reset()
        removeSurface()
        restingBackdrop?.remove()
        restingBackdrop = nil
        metal?.remove()
        metal = nil
    }

    private func removeSurface() {
        LoomLayerTransaction.begin(animated: false)
        contentMask.removeAllAnimations()
        surface?.remove()
        surface = nil
        cleanup = nil
        LoomLayerTransaction.commit()
    }
}
