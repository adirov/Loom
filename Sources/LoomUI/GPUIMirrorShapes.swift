#if (DEBUG || LOOM_BENCH) && os(macOS)
import Foundation
import LoomCore
import LoomCoreAnimation

struct GPUIMirrorNode {
    let state: GPUILayerState
    var space: GPUIMirrorSpace
    var layer: CALayer { state.layer }
    var shown: CALayer { state.shown }
    var kind: GPUIMirrorKind { state.kind }
    var bounds: CGRect { state.geometry.bounds }
    var rect: CGRect { space.rect(bounds) }

    func clipped(to rect: CGRect) -> GPUIMirrorNode {
        var inner = self
        inner.space.clip = space.clip.intersection(rect)
        return inner
    }

    var radii: GPUIRadii {
        if kind == .material, case let .glass(cornerRadius)? = layer.hostMaterial {
            return space.radii(cornerRadius, corners: .init(rawValue: 15), size: bounds.size)
        }
        return space.radii(state.cornerRadius, corners: state.maskedCorners, size: bounds.size,
                           continuousExpansion: state.isContinuous ? CALayer.loomContinuousCornerExpansion : nil)
    }
}

extension GPUIMirrorSpace {
    func radii(_ radius: CGFloat, corners: CACornerMask, size: CGSize, continuousExpansion: CGFloat? = nil) -> GPUIRadii {
        GPUIRadii(radius: radius, size: size, scale: scale, flipped: flipped,
                  minY: (corners.contains(.layerMinXMinYCorner), corners.contains(.layerMaxXMinYCorner)),
                  maxY: (corners.contains(.layerMinXMaxYCorner), corners.contains(.layerMaxXMaxYCorner)),
                  continuousExpansion: continuousExpansion)
    }
}

func gpuiRoundedPath(_ path: CGPath) -> (CGRect, CGFloat)? {
    let rect = path.boundingBoxOfPath
    guard !rect.isEmpty else { return nil }
    if path == CGPath(rect: rect, transform: nil) { return (rect, 0) }
    let radius = GPUIRoundedOutline.radius(in: rect, end: path.currentPoint, corner: GPUIMirrorResources.commands(path).first { $0.verb == .cubic }?.third)
    guard let radius, path == CGPath(roundedRect: rect, cornerWidth: radius, cornerHeight: radius, transform: nil) else { return nil }
    return (rect, radius)
}

private func material(_ layer: CALayer) -> (base: CGColor, tint: CGColor?, flat: CGColor) {
    var node = layer.superlayer
    var backdrop = GPUIMaterialBackdrop<CGColor>()
    while let ancestor = node {
        let theme = ((ancestor.delegate as AnyObject?) as? LoomView)?.theme ?? (ancestor as? LoomLayerHostRootLayer)?.host?.renderer.theme
        if backdrop.isSettled(theme: theme?.colors["background"], opaque: ancestor.backgroundColor.flatMap { $0.alpha == 1 ? $0 : nil }) { break }
        node = ancestor.superlayer
    }
    return tinted(layer, over: backdrop.color ?? layer.hostWindowBackground)
}

private func tinted(_ layer: CALayer, over base: CGColor) -> (base: CGColor, tint: CGColor?, flat: CGColor) {
    var tint = layer.backgroundColor
    let surface = (layer.superlayer as? LoomLayer)?.surface
    if let slot = surface?.hostedGlass, slot.layer === layer, let spec = slot.spec {
        tint = spec.tint
    }
    if let glass = surface?.glass, glass.root === layer,
       let rgba = glass.key?.tint, rgba.count == 4 {
        tint = CGColor(colorSpace: LoomRasterSpace.sRGB, components: rgba)
    }
    guard let tint, tint.alpha > 0, let fg = tint.converted(to: LoomRasterSpace.sRGB, intent: .defaultIntent, options: nil)?.components,
          let bg = base.converted(to: LoomRasterSpace.sRGB, intent: .defaultIntent, options: nil)?.components,
          let mixed = GPUIMaterialBackdrop<CGColor>.mix(fg, over: bg) else {
        let flat = base.copy(alpha: 1) ?? base
        return (flat, nil, flat)
    }
    return (base, tint, CGColor(colorSpace: LoomRasterSpace.sRGB, components: mixed) ?? base)
}

private extension GPUIGlassLook {
    init(_ look: GPUIMaterialLook) {
        switch look {
        case .lightGlass: self = .lightGlass
        case .darkGlass: self = .darkGlass
        case .lightVisual: self = .lightVisual
        case .darkVisual: self = .darkVisual
        }
    }
}

private func look(_ layer: CALayer, base: CGColor) -> (GPUIGlassLook, isLinear: Bool)? {
    if let filters = LoomBackdropFilters(layer) {
        return (GPUIGlassLook(blur: filters.blur, chroma: filters.saturation, level: filters.brightness), true)
    }
    if let material = layer.hostMaterial {
        guard let look = GPUIMaterialLook(material, dark: layer.isHostDark) else { return nil }
        return (GPUIGlassLook(look), false)
    }
    var dark = LoomGlassSpecPolicy.lightness(base) < 0.5, blursOnly = false, hasSystemGlass = false
    let surface = (layer.superlayer as? LoomLayer)?.surface
    if let glass = surface?.glass, glass.root === layer {
        dark = glass.key?.dark ?? dark
    } else if let slot = surface?.hostedGlass, slot.layer === layer, let spec = slot.spec {
        if let appearance = spec.appearance { dark = appearance == "dark" }
        blursOnly = spec.forceBlur
    }
    if #available(macOS 26.0, *) { hasSystemGlass = true }
    return (GPUIGlassLook(GPUIMaterialLook(dark: dark, blursOnly: blursOnly, hasSystemGlass: hasSystemGlass)), false)
}

private func controlPoints(_ function: CAMediaTimingFunction) -> SIMD4<Float> {
    var a: [Float] = [0, 0], b: [Float] = [0, 0]
    function.getControlPoint(at: 1, values: &a)
    function.getControlPoint(at: 2, values: &b)
    return SIMD4(a[0], a[1], b[0], b[1])
}

private func eased(_ value: Double, by function: CAMediaTimingFunction?) -> Double {
    guard let function else { return value }
    let c = controlPoints(function)
    return GPUIReplicaTiming.eased(value, (c.x, c.y), (c.z, c.w))
}

private func replicaTiming(_ animation: CAPropertyAnimation) -> GPUIReplicaTiming {
    GPUIReplicaTiming(begin: animation.beginTime, duration: animation.duration, speed: Double(animation.speed), offset: animation.timeOffset,
                      autoreverses: animation.autoreverses, repeatDuration: animation.repeatDuration, repeatCount: Double(animation.repeatCount),
                      fillsBackwards: animation.fillMode == .backwards || animation.fillMode == .both,
                      fillsForwards: animation.fillMode == .forwards || animation.fillMode == .both)
}

private func replicaValue(_ animation: CAPropertyAnimation, at time: Double) -> Any? {
    let timing = replicaTiming(animation)
    guard let t = timing.position(at: time) else { return nil }
    var fraction = eased(t / timing.duration, by: animation.timingFunction)
    let a: Any?, b: Any?
    if let basic = animation as? CABasicAnimation {
        a = basic.fromValue
        b = basic.toValue
        if let spring = basic as? CASpringAnimation { fraction = LoomResidualCurve.spring(spring, t) }
    } else if let frames = animation as? CAKeyframeAnimation, let values = frames.values, !values.isEmpty {
        let times = frames.keyTimes
        let frame = GPUIReplicaFrame(at: fraction, count: values.count, discrete: frames.calculationMode == .discrete) { index in
            times.flatMap { $0.indices.contains(index) ? $0[index].doubleValue : nil }
        }
        switch frame {
        case let .still(index): return values[index]
        case let .moving(index, share):
            a = values[index]
            b = values[index + 1]
            fraction = share
            if let curves = frames.timingFunctions, curves.indices.contains(index) { fraction = eased(share, by: curves[index]) }
        }
    } else { return nil }
    guard let start = a as? NSNumber, let end = b as? NSNumber else { return nil }
    return NSNumber(value: GPUIReplicaTiming.between(start.doubleValue, end.doubleValue, fraction))
}

private func replicaCopy(_ layer: CALayer, at time: Double, into stroke: ReplicaStroke? = nil) -> CALayer? {
    let base = stroke == nil ? layer.presentation() ?? layer : layer
    let sample: CALayer
    if let shape = base as? CAShapeLayer {
        let copy = stroke ?? CAShapeLayer()
        copy.path = shape.path
        copy.fillColor = shape.fillColor
        copy.fillRule = shape.fillRule
        copy.strokeColor = shape.strokeColor
        copy.lineWidth = shape.lineWidth
        copy.lineCap = shape.lineCap
        copy.lineJoin = shape.lineJoin
        copy.miterLimit = shape.miterLimit
        copy.lineDashPattern = shape.lineDashPattern
        copy.lineDashPhase = shape.lineDashPhase
        copy.strokeStart = shape.strokeStart
        copy.strokeEnd = shape.strokeEnd
        sample = copy
    } else if let gradient = base as? CAGradientLayer {
        let copy = CAGradientLayer()
        copy.colors = gradient.colors
        copy.locations = gradient.locations
        copy.type = gradient.type
        copy.startPoint = gradient.startPoint
        copy.endPoint = gradient.endPoint
        sample = copy
    } else if base is CAReplicatorLayer { return nil }
    else { sample = CALayer() }
    sample.anchorPoint = base.anchorPoint
    sample.zPosition = base.zPosition
    sample.transform = base.transform
    sample.sublayerTransform = base.sublayerTransform
    sample.opacity = base.opacity
    sample.backgroundColor = base.backgroundColor
    sample.borderColor = base.borderColor
    sample.borderWidth = base.borderWidth
    sample.cornerRadius = base.cornerRadius
    sample.maskedCorners = base.maskedCorners
    sample.loomCopyCornerCurve(from: base)
    sample.masksToBounds = base.masksToBounds
    sample.shadowColor = base.shadowColor
    sample.shadowOpacity = base.shadowOpacity
    sample.shadowRadius = base.shadowRadius
    sample.shadowOffset = base.shadowOffset
    sample.shadowPath = base.shadowPath
    sample.isGeometryFlipped = base.isGeometryFlipped
    sample.contents = base.contents
    sample.contentsScale = base.contentsScale
    sample.contentsGravity = base.contentsGravity
    sample.contentsRect = base.contentsRect
    sample.contentsCenter = base.contentsCenter
    let geometry = LoomLayerPresentation.geometry(of: layer, at: time)
    sample.position = geometry.position
    sample.bounds = geometry.bounds
    return sample
}

private func replicaSample(_ layer: CALayer, time: Double, delay: Double) -> CALayer? {
    guard let keys = layer.animationKeys(), !keys.isEmpty else { return nil }
    if delay == 0, !keys.contains(where: { key in
        guard let animation = layer.animation(forKey: key) as? CAPropertyAnimation, animation.beginTime != 0 else { return false }
        return animation.keyPath.flatMap(GPUIReplicaProperty.init)?.redrawsShape == true
    }) { return nil }
    guard let sample = replicaCopy(layer, at: time - delay) else { return nil }
    let local = layer.convertTime(time, from: nil) - delay * Double(layer.speed)
    for key in keys {
        guard let animation = layer.animation(forKey: key) as? CAPropertyAnimation, let path = animation.keyPath,
              let value = replicaValue(animation, at: local) else { continue }
        let property = GPUIReplicaProperty(rawValue: path)
        if property == .transform, let transform = value as? NSValue { sample.transform = transform.caTransform3DValue }
        guard let number = value as? NSNumber else { continue }
        switch property {
        case .opacity: sample.opacity = number.floatValue
        case .strokeStart: (sample as? CAShapeLayer)?.strokeStart = CGFloat(number.doubleValue)
        case .strokeEnd: (sample as? CAShapeLayer)?.strokeEnd = CGFloat(number.doubleValue)
        case .lineWidth: (sample as? CAShapeLayer)?.lineWidth = CGFloat(number.doubleValue)
        case .lineDashPhase: (sample as? CAShapeLayer)?.lineDashPhase = CGFloat(number.doubleValue)
        case .rotation, .rotationZ, .scale: sample.setValue(number, forKeyPath: path)
        case .transform, nil: break
        }
    }
    return sample
}

private final class ReplicaStroke: CAShapeLayer {
    private(set) var source: CAShapeLayer?
    private(set) var start: CGFloat = 0
    var look: ShapeLook?
    var pen: ShapePen?
    private var key = ""
    private var frames: CAKeyframeAnimation?
    private var track: GPUIReplicaScalar?
    private var rest: CGFloat = 0
    private var local = 0.0
    private var rate = 1.0

    static func follow(_ layer: CAShapeLayer, at time: Double) -> ReplicaStroke? {
        guard let keys = layer.animationKeys(), keys.count == 1,
              let frames = layer.animation(forKey: keys[0]) as? CAKeyframeAnimation,
              frames.keyPath == "strokeStart", frames.beginTime != 0, !frames.isAdditive, !frames.isCumulative,
              frames.calculationMode == .linear, frames.timingFunction == nil, frames.path == nil,
              let values = frames.values as? [NSNumber], let times = frames.keyTimes, let functions = frames.timingFunctions,
              let track = GPUIReplicaScalar(timing: replicaTiming(frames), values: values.map(\.doubleValue),
                                            times: times.map(\.doubleValue), curves: functions.map(controlPoints)),
              case let stroke = ReplicaStroke(), replicaCopy(layer, at: time, into: stroke) === stroke else { return nil }
        stroke.source = layer
        stroke.key = keys[0]
        stroke.frames = frames
        stroke.track = track
        stroke.rest = layer.strokeStart
        return stroke.begin(at: time) ? stroke : nil
    }

    func begin(at time: Double) -> Bool {
        guard let source, let frames, source.animation(forKey: key) === frames else { return false }
        local = source.convertTime(time, from: nil)
        rate = Double(source.speed)
        return true
    }

    func move(by delay: Double) {
        start = track?.value(at: local - delay * rate).map { CGFloat($0) } ?? rest
    }
}

private struct ShapeLook {
    let path: CGPath?
    let box: CGRect
    let fill, stroke: UInt32
    let width, end: CGFloat
    let miterLimit: CGFloat?

    init?(_ layer: CAShapeLayer, outline: GPUIOutline?, in mirror: GPUIMirror) {
        path = outline == nil ? layer.path : nil
        guard let box = outline?.box ?? path?.boundingBox, !box.isNull else { return nil }
        self.box = box
        fill = mirror.color(layer.fillColor)
        stroke = mirror.color(layer.strokeColor)
        width = layer.lineWidth
        end = layer.strokeEnd
        miterLimit = layer.lineJoin == .miter ? layer.miterLimit : nil
    }
}

private struct ShapePen {
    let cap: GPUIPath.Cap
    let join: GPUIPath.Join
    let miterLimit, dashPhase: Float
    let dashes: [Float]

    init(_ layer: CAShapeLayer) {
        cap = layer.lineCap == .round ? .round : layer.lineCap == .square ? .square : .butt
        join = layer.lineJoin == .round ? .round : layer.lineJoin == .bevel ? .bevel : .miter
        miterLimit = Float(layer.miterLimit)
        dashPhase = Float(layer.lineDashPhase)
        dashes = GPUIShapeStroke.dashes(layer.lineDashPattern?.map(\.floatValue) ?? [])
    }
}

@objc(LoomGPUIMirrorShapes)
final class GPUIMirrorShapes: NSObject, GPUIMirrorHook {
    private var samplesStroke = false
    private var stroke: ReplicaStroke?

    func shown(_ layer: CALayer, delay: Double, in mirror: GPUIMirror) -> CALayer? {
        guard delay != 0 || layer is CAShapeLayer else { return nil }
        if samplesStroke, let shape = layer as? CAShapeLayer {
            if delay == 0, stroke == nil { stroke = ReplicaStroke.follow(shape, at: mirror.time) }
            if let stroke, stroke.source === shape {
                stroke.move(by: delay)
                return stroke
            }
        }
        return replicaSample(layer, time: mirror.time, delay: delay)
    }

    func advance(_ shown: CALayer, delay: Double, in mirror: GPUIMirror) -> Bool {
        guard samplesStroke, let shown = shown as? ReplicaStroke else { return false }
        if delay == 0, stroke == nil, shown.begin(at: mirror.time) { stroke = shown }
        guard stroke === shown else { return false }
        shown.move(by: delay)
        mirror.keepAnimating()
        return true
    }

    func clip(_ mask: GPUILayerState, of owner: GPUIMirrorNode, in mirror: GPUIMirror) -> (rect: CGRect, radii: GPUIRadii)? {
        guard mask.kind == .shape, mask.outline == nil, mirror.isLeaf(mask), let shown = mask.shown as? CAShapeLayer, let path = shown.path,
              case let rule = GPUIShapeClip(hasContents: mask.contents != nil, opacity: mask.opacity, shadowOpacity: mask.shadowOpacity, borderWidth: mask.borderWidth,
                                            background: mask.background, lineWidth: shown.lineWidth, masksToBounds: mask.masksToBounds,
                                            cornerRadius: mask.cornerRadius, bounds: mask.geometry.bounds),
              rule.paintsOnlyFill(fill: mirror.color(shown.fillColor), stroke: mirror.color(shown.strokeColor)),
              let (rect, radius) = gpuiRoundedPath(path), rule.keepsWhole(rect) else { return nil }
        let space = owner.space.child(mask.geometry, of: owner.state.geometry).space
        guard GPUIMirrorSpace.isAligned(space.upright), GPUIShapeClip.keepsRound(horizontal: space.upright.a, vertical: space.upright.d) else { return nil }
        let r = Float(radius * space.scale)
        return (space.rect(rect), GPUIRadii(topLeft: r, topRight: r, bottomRight: r, bottomLeft: r))
    }

    func paint(_ node: GPUIMirrorNode, in mirror: GPUIMirror) -> GPUIMirrorPainted {
        switch node.kind {
        case .shape:
            if let layer = node.shown as? CAShapeLayer { shape(layer, node: node, mirror: mirror) }
        case .gradient:
            if let layer = node.shown as? CAGradientLayer { gradient(layer, node: node, mirror: mirror) }
        case .replicator:
            guard let group = node.shown as? CAReplicatorLayer else { return .paint }
            var transform = CATransform3DIdentity
            let replicas = GPUIReplicas(count: group.instanceCount, color: group.instanceColor.map { mirror.color($0.copy(alpha: 1)) } ?? 0xFFFFFFFF,
                                        alpha: Float(group.instanceColor?.alpha ?? 1),
                                        colorOffsets: SIMD3(group.instanceRedOffset, group.instanceGreenOffset, group.instanceBlueOffset),
                                        alphaOffset: group.instanceAlphaOffset, delay: group.instanceDelay)
            let outer = (samplesStroke, stroke)
            samplesStroke = replicas.delay != 0 && replicas.count > 1
            stroke = nil
            defer { (samplesStroke, stroke) = outer }
            for index in replicas.indices {
                let mark = mirror.items.count
                mirror.children(of: node, transform: transform, opacity: replicas.opacity(index), delay: replicas.delay(index))
                if let tint = replicas.tint(index) { mirror.recolor(from: mark) { GPUIReplicas.tinted($0, by: tint) } }
                transform = CATransform3DConcat(transform, group.instanceTransform)
            }
            return .subtree
        case .material:
            let slot = (node.layer.superlayer as? LoomLayer)?.surface?.hostedGlass
            let hosted = slot?.layer === node.layer
            let painted: GPUIMirrorPainted = hosted || node.layer is LoomGlassLayer ? .subtree : .paint
            guard node.rect.intersects(node.space.clip) else { return painted }
            let (base, tint, flat) = material(node.layer)
            var radii = node.radii
            if hosted, let radius = slot?.spec?.radius {
                radii = node.space.radii(radius, corners: node.state.maskedCorners, size: node.bounds.size)
            }
            if let (kept, isLinear) = look(node.layer, base: base) {
                var look = kept
                look.blur *= Float(node.space.scale)
                let shade = mirror.color(tint)
                look.lift(for: shade)
                mirror.emit(.backdrop(GPUIBackdrop(rect: node.rect, radii: radii, look: look, tint: shade, fallback: mirror.color(flat), isLinear: isLinear)))
            } else {
                mirror.emit(.quad(GPUIQuad(rect: node.rect, radii: radii, fill: mirror.color(flat))))
            }
            return painted
        case .emitter: return .subtree
        default: return .unsupported
        }
        return .paint
    }

    private func shape(_ layer: CAShapeLayer, node: GPUIMirrorNode, mirror: GPUIMirror) {
        let outline = node.state.outline, replica = layer as? ReplicaStroke
        guard let look = replica?.look ?? ShapeLook(replica?.source ?? layer, outline: outline, in: mirror) else { return }
        replica?.look = look
        let line = GPUIShapeStroke(color: look.stroke, width: look.width, from: replica?.start ?? layer.strokeStart, to: look.end, miterLimit: look.miterLimit)
        guard look.fill != 0 || line.isShown else { return }
        let drawn = node.space.rect(look.box.insetBy(dx: -line.reach, dy: -line.reach))
        mirror.include(drawn)
        guard drawn.intersects(node.space.clip) else { return }
        guard let key = outline.map(mirror.resources.path) ?? look.path.map(mirror.resources.path) else { return }
        func emit() {
            if look.fill != 0 {
                mirror.emit(.path(GPUIPath(resource: key, color: look.fill, evenOdd: layer.fillRule == .evenOdd)))
            }
            if line.isShown {
                let pen = replica?.pen ?? ShapePen(layer)
                replica?.pen = pen
                mirror.emit(.path(GPUIPath(resource: key, paint: .stroke, color: look.stroke, width: Float(look.width),
                                           cap: pen.cap, join: pen.join, miterLimit: pen.miterLimit, trimStart: line.start,
                                           trimEnd: line.end, dashPhase: pen.dashPhase, dashes: pen.dashes)))
            }
        }
        if node.space.local.isIdentity { emit() }
        else { mirror.withLocalSpace(node) { _ in emit() } }
    }

    private func gradient(_ layer: CAGradientLayer, node: GPUIMirrorNode, mirror: GPUIMirror) {
        guard let colors = layer.colors as? [CGColor], GPUIGradientStops.canPaint(colors.count), !node.rect.isEmpty, node.rect.intersects(node.space.clip) else { return }
        var kind = GPUIGradient.Kind.linear
        if layer.type == .radial { kind = .radial }
        if #available(macOS 10.14, *), layer.type == .conic { kind = .sweep }
        let flipped = node.space.flipped
        let locations = layer.locations ?? []
        let stops = GPUIGradientStops.make(colors.count, locations: locations.count, turnsBack: kind == .sweep && !flipped, location: { locations[$0].floatValue }) {
            GPUIGradientStops.color(mirror.color(colors[$0]), alpha: colors[$0].alpha, opaque: mirror.color(colors[$0].copy(alpha: 1)))
        }
        mirror.emit(.gradient(GPUIGradient(kind: kind, rect: node.rect, radii: node.radii,
                                            start: GPUIGradientStops.point(layer.startPoint, flipped: flipped),
                                            end: GPUIGradientStops.point(layer.endPoint, flipped: flipped), stops: stops)))
    }
}
#endif
