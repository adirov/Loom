import Foundation
import LoomCore
import LoomCoreAnimationCA
import LoomGeometry

final class LoomCardFlip {
    private static var key = 0
    private static var hasFlips = false

    private static func makeFace() -> CALayer {
        let layer = LoomActionlessCALayer()
        layer.edgeAntialiasingMask = []
        return layer
    }

    private weak var host: CALayer?
    private let container = LoomCardFlip.makeFace()
    private var savedFrame: CGRect = .zero
    private var savedIndex: UInt32 = 0
    private weak var savedSuperlayer: CALayer?

    static func snapshot(_ layer: CALayer) -> CGImage? {
        let flipped = layer.contentsAreFlipped() || layer.isGeometryFlipped || layer.superlayer?.contentsAreFlipped() == true
        return LoomRaster.image(in: layer.bounds, scale: max(1, layer.contentsScale), flipped: flipped, space: LoomRasterSpace.sRGB) { layer.render(in: $0) }
    }

    static func running(on layer: CALayer) -> LoomCardFlip? {
        guard hasFlips else { return nil }
        return objc_getAssociatedObject(layer, &key) as? LoomCardFlip
    }

    static func finish(on layer: CALayer) { running(on: layer)?.finish() }

    func containsHost(in parent: CALayer, frame: CGRect) -> Bool {
        container.superlayer === parent && savedFrame == frame
    }

    @discardableResult
    static func start(host: CALayer, from snapshot: CGImage, cornerRadius: CGFloat) -> LoomCardFlip? {
        finish(on: host)
        guard let superlayer = host.superlayer, let index = superlayer.sublayers?.firstIndex(where: { $0 === host }) else { return nil }
        let flip = LoomCardFlip()
        flip.begin(host: host, superlayer: superlayer, index: UInt32(index), snapshot: snapshot, cornerRadius: cornerRadius)
        hasFlips = true
        objc_setAssociatedObject(host, &key, flip, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return flip
    }

    private func face(_ bounds: CGRect, radius: CGFloat) -> (CALayer, CALayer) {
        let face = LoomCardFlip.makeFace()
        face.frame = bounds
        face.isDoubleSided = false
        face.masksToBounds = true
        face.cornerRadius = radius
        if #available(macOS 10.15, *) { face.cornerCurve = .circular }
        let shade = LoomCardFlip.makeFace()
        shade.frame = bounds
        shade.backgroundColor = LoomColorPickerPalette.cardShade
        shade.cornerRadius = radius
        if #available(macOS 10.15, *) { shade.cornerCurve = .continuous }
        shade.opacity = 0
        return (face, shade)
    }

    private func begin(host: CALayer, superlayer: CALayer, index: UInt32, snapshot: CGImage, cornerRadius: CGFloat) {
        self.host = host
        savedSuperlayer = superlayer
        savedIndex = index
        savedFrame = host.frame
        let bounds = CGRect(origin: .zero, size: savedFrame.size)
        LoomLayerTransaction.begin(animated: false)
        container.frame = savedFrame
        container.masksToBounds = false
        var perspective = CATransform3DIdentity
        perspective.m34 = -1.0 / 650.0
        container.sublayerTransform = perspective
        let (outgoing, outgoingShade) = face(bounds, radius: cornerRadius)
        let image = LoomCardFlip.makeFace()
        image.frame = bounds
        image.contents = snapshot
        image.contentsScale = host.contentsScale
        image.contentsGravity = .resize
        outgoing.addSublayer(image)
        outgoing.addSublayer(outgoingShade)
        let (incoming, incomingShade) = face(bounds, radius: cornerRadius)
        superlayer.insertSublayer(container, at: index + 1)
        host.removeFromSuperlayer()
        host.frame = bounds
        incoming.addSublayer(host)
        incoming.addSublayer(incomingShade)
        container.addSublayer(outgoing)
        container.addSublayer(incoming)
        LoomLayerTransaction.commit()

        let shades = LoomCardFlipCurve.shadeValues().map { NSNumber(value: $0) }
        let scales = LoomCardFlipCurve.scaleValues().map { NSNumber(value: $0) }
        let timing = CAMediaTimingFunction(name: .easeOut)
        LoomLayerTransaction.begin()
        CATransaction.setCompletionBlock { [weak self] in self?.finish() }
        let scale = CAKeyframeAnimation("transform.scale", values: scales, seconds: LoomCardFlipCurve.duration, curve: timing)
        container.add(scale, forKey: "flipScale")
        for (index, entry) in [(outgoing, outgoingShade), (incoming, incomingShade)].enumerated() {
            let shade = CAKeyframeAnimation("opacity", values: shades, seconds: LoomCardFlipCurve.duration, curve: timing)
            entry.1.add(shade, forKey: "flipShade")
            let angles = LoomCardFlipCurve.faceRotationAngles(isOutgoing: index == 0)
            entry.0.transform = CATransform3DMakeRotation(CGFloat(angles.to), 0, 1, 0)
            let rotation = CABasicAnimation("transform.rotation.y", from: NSNumber(value: angles.from), to: NSNumber(value: angles.to), seconds: LoomCardFlipCurve.duration, curve: timing)
            entry.0.add(rotation, forKey: "flipRotation")
        }
        LoomLayerTransaction.commit()
    }

    func finish() {
        guard let host = host else { container.removeFromSuperlayer(); return }
        self.host = nil
        objc_setAssociatedObject(host, &LoomCardFlip.key, nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        LoomLayerTransaction.begin(animated: false)
        let restored = LoomCardFlipCurve.restoredFrame(current: LoomRect(host.frame), saved: LoomRect(savedFrame))
        host.removeFromSuperlayer()
        if let superlayer = savedSuperlayer, container.superlayer === superlayer, let index = superlayer.sublayers?.firstIndex(where: { $0 === container }) {
            superlayer.insertSublayer(host, at: UInt32(index))
        } else {
            savedSuperlayer?.insertSublayer(host, at: min(savedIndex, UInt32(savedSuperlayer?.sublayers?.count ?? 0)))
        }
        host.frame = restored.cgRect
        container.removeFromSuperlayer()
        LoomLayerTransaction.commit()
    }
}

final class TextRoll {
    private struct Column {
        let cells: [CALayer]
        let steps: Int
        let height: CGFloat
    }

    let container: CALayer = {
        let l = CALayer()
        l.anchorPoint = .zero
        l.actions = ["position": NSNull(), "bounds": NSNull(), "sublayers": NSNull()]
        return l
    }()
    let string: NSString
    let size: CGSize
    private let color: CGColor
    private let scale: CGFloat
    private var columns: [Column] = []

    init?(box: TextBox, color: CGColor, turns: Int, scale: CGFloat, space: CGColorSpace) {
        guard box.lines.count == 1, let line = box.lines.first, let origin = box.origins.first, !box.truncated else { return nil }
        let string = box.string
        let excluded = (box.images.map(\.range) + box.emojis.map(\.range)).map { $0.location..<NSMaxRange($0) }
        guard let plan = TextRollModel.plan(in: string as String, outsideUnits: excluded, turns: turns) else { return nil }
        self.string = string
        self.size = box.size
        self.color = color
        self.scale = scale

        let source = LoomCoreTextBackend.DigitSource(box: box, line: line, color: color)
        let window = CGRect(x: 0, y: -3, width: box.size.width, height: box.size.height + 6)
        let baseline = origin.y - window.minY
        let pen = origin.x
        let smooth = box.key.smooth

        LoomLayerTransaction.begin(animated: false)
        container.frame = CGRect(origin: .zero, size: box.size)
        if !plan.still.isEmpty {
            let layer = CALayer()
            layer.frame = window
            layer.contentsScale = scale
            layer.contents = TextRoll.render(LoomDrawnLine(source.excluding(plan.digits.map(\.digit.unit))), at: CGPoint(x: pen, y: baseline), size: window.size, scale: scale, space: space, smooth: smooth)
            container.addSublayer(layer)
        }
        var images: [String: CGImage] = [:]
        for item in plan.digits {
            let index = item.digit.unit, steps = item.steps
            let span = line.visualSpans(NSRange(location: index, length: 1))[0]
            let finalAdvance = span.upperBound - span.lowerBound
            let (font, cacheIndex, variants) = source.variants(at: index, through: min(steps, 9))
            let advances = variants.map { LoomDrawnLine($0).extent.width }
            let widest = max(finalAdvance, advances.max() ?? 0)
            let glyphMinX = pen + span.lowerBound
            let center = glyphMinX + finalAdvance / 2
            let minX = floor(center - widest / 2) - 2
            let maxX = ceil(center + widest / 2) + 2
            let frame = CGRect(x: minX, y: window.minY, width: maxX - minX, height: window.height)
            let mid = baseline - (font.map(LoomDrawnLine.capHeight(of:)) ?? LoomDrawnLine(line).extent.ascent / 2) / 2
            let height = font.map(LoomDrawnLine.height(of:)) ?? window.height
            var cells: [CALayer] = []
            cells.reserveCapacity(steps + 1)
            for step in 0...steps {
                let value = step % 10
                let x = glyphMinX - minX + (finalAdvance - advances[value]) / 2
                let key = "\(value)|\(cacheIndex)|\(x)|\(frame.width)"
                let image: CGImage?
                if let cached = images[key] {
                    image = cached
                } else {
                    image = TextRoll.render(LoomDrawnLine(variants[value]), at: CGPoint(x: x, y: baseline), size: frame.size, scale: scale, space: space, smooth: smooth)
                    images[key] = image
                }
                let cell = CALayer()
                cell.contentsScale = scale
                cell.anchorPoint = CGPoint(x: (center - minX) / frame.width, y: mid / frame.height)
                cell.frame = frame
                cell.contents = image
                cell.opacity = step == 0 ? 1 : 0
                container.addSublayer(cell)
                cells.append(cell)
            }
            if steps > 0 { columns.append(Column(cells: cells, steps: steps, height: height)) }
        }
        LoomLayerTransaction.commit()
    }

    func isDrawn(in color: CGColor, scale: CGFloat) -> Bool {
        CFEqual(self.color, color) && self.scale == scale
    }

    static func render(_ line: LoomDrawnLine, at position: CGPoint, size: CGSize, scale: CGFloat, space: CGColorSpace, smooth: Bool) -> CGImage? {
        let pw = Int((size.width * scale).rounded(.up)), ph = Int((size.height * scale).rounded(.up))
        guard pw > 0, ph > 0, pw <= LoomRuntimeLimits.bitmapSide, ph <= LoomRuntimeLimits.bitmapSide, let bitmap = LoomBitmap(width: pw, height: ph, space: space) else { return nil }
        let ctx = bitmap.context
        ctx.scaleBy(x: scale, y: scale)
        ctx.configureGlyphs(smooth: smooth)
        ctx.textMatrix = .identity
        ctx.textPosition = CGPoint(x: position.x, y: size.height - position.y)
        line.draw(in: ctx)
        return bitmap.makeImage()
    }

    @inline(__always)
    static func morph(_ distance: CGFloat, height: CGFloat) -> (CATransform3D, Float) {
        let sample = TextRollModel.morph(Double(distance), height: Double(height))
        let scale = CGFloat(sample.scale)
        return (CATransform3DScale(CATransform3DMakeTranslation(0, CGFloat(sample.offsetY), 0), scale, scale, 1), sample.opacity)
    }

    func play(at start: CFTimeInterval, duration: Double, curve: LoomTiming, completion: @escaping () -> Void) {
        guard duration > 0 else {
            completion()
            return
        }
        let progress = TextRollModel.progressSamples(duration: duration, curve: curve)
        let begin = container.convertTime(start, from: nil)
        var first = true
        LoomLayerTransaction.begin(animated: false)
        for column in columns {
            for (step, cell) in column.cells.enumerated() {
                let morphs = progress.map { TextRoll.morph(CGFloat(step) - CGFloat($0) * CGFloat(column.steps), height: column.height) }
                guard morphs.contains(where: { $0.1 > 0 }) else { continue }
                let transform = CAKeyframeAnimation(keyPath: "transform")
                transform.values = morphs.map { NSValue(caTransform3D: $0.0) }
                let opacity = CAKeyframeAnimation(keyPath: "opacity")
                opacity.values = morphs.map { NSNumber(value: $0.1) }
                for a in [transform, opacity] {
                    a.duration = duration
                    a.calculationMode = .linear
                    a.beginTime = begin
                    a.fillMode = .both
                    a.isRemovedOnCompletion = false
                }
                if first {
                    first = false
                    opacity.delegate = LoomAnimationCompletion { _ in completion() }
                }
                cell.add(transform, forKey: "rollTransform")
                cell.add(opacity, forKey: "rollOpacity")
            }
        }
        LoomLayerTransaction.commit()
        if first { completion() }
    }

    func remove() {
        LoomLayerTransaction.begin(animated: false)
        container.removeFromSuperlayer()
        LoomLayerTransaction.commit()
    }
}

final class LoomRippleLayer: CALayer {
    static let growDuration: CFTimeInterval = LoomRippleGeometry.growDuration
    static let fadeDuration: CFTimeInterval = LoomRippleGeometry.fadeDuration
    static let growCurve = CAMediaTimingFunction(
        controlPoints: Float(LoomRippleGeometry.growControlPoints.0),
        Float(LoomRippleGeometry.growControlPoints.1),
        Float(LoomRippleGeometry.growControlPoints.2),
        Float(LoomRippleGeometry.growControlPoints.3)
    )

    let wave = CAShapeLayer()

    override func action(forKey event: String) -> CAAction? { nil }

    static func radius(from point: CGPoint, in bounds: CGRect) -> CGFloat {
        LoomRippleGeometry.radius(from: LoomPoint(point), in: LoomRect(bounds))
    }

    static func grow(in host: CALayer, at point: CGPoint, color: CGColor) -> LoomRippleLayer? {
        let bounds = host.bounds
        guard let waveRect = LoomRippleGeometry.waveFrame(from: LoomPoint(point), in: LoomRect(bounds)) else { return nil }
        let ripple = LoomRippleLayer()
        LoomLayerTransaction.begin(animated: false)
        ripple.frame = bounds
        ripple.cornerRadius = host.cornerRadius
        ripple.loomCopyCornerCurve(from: host)
        ripple.maskedCorners = host.maskedCorners
        ripple.masksToBounds = true
        ripple.wave.frame = waveRect.cgRect
        ripple.wave.path = CGPath(ellipseIn: ripple.wave.bounds, transform: nil)
        ripple.wave.fillColor = color
        ripple.addSublayer(ripple.wave)
        let layers = host.sublayers ?? []
        let index = layers.firstIndex { !LoomLayerOrder.isUnderlay($0) } ?? layers.count
        host.insertSublayer(ripple, at: UInt32(index))
        (host as? LoomLayer)?.hasRipples = true
        let grow = CABasicAnimation("transform.scale", from: 0.0, to: 1.0, seconds: growDuration, curve: growCurve)
        ripple.wave.add(grow, forKey: "grow")
        LoomLayerTransaction.commit()
        return ripple
    }

    func fade() {
        LoomLayerTransaction.begin(animated: false)
        CATransaction.setCompletionBlock { [weak self] in self?.removeFromSuperlayer() }
        let fade = CABasicAnimation("opacity", from: presentation()?.opacity ?? opacity, to: 0.0, seconds: LoomRippleLayer.fadeDuration)
        opacity = 0
        add(fade, forKey: "fade")
        LoomLayerTransaction.commit()
    }
}

extension LoomView {
    func beginRipple(_ e: Element, at p: CGPoint) {
        endRipple()
        guard let ref = LoomPressFeedback.rippleColor(of: e, defaultFeedback: e.defaultFeedback),
              let color = appliedTheme.colorOrNil(ref),
              let host = rustPage?.isLive == true ? rustPage?.rippleHost(of: e) : layer(of: e) else { return }
        activeRipple = LoomRippleLayer.grow(in: host, at: host.convert(p, from: content), color: color)
        if let ripple = activeRipple, ripple.cornerRadius == 0, e.style.pathData.isEmpty, let radii = LoomCornerRadii(e.style.corners, fallback: e.style.cornerRadius) {
            let mask = CAShapeLayer()
            mask.path = radii.path(ripple.bounds)
            ripple.mask = mask
        }
    }

    func endRipple() {
        guard let ripple = activeRipple else { return }
        activeRipple = nil
        ripple.fade()
    }
}

public enum LoomLayerConceal {
    public static func hide(_ layers: [CALayer], key: String, safety: CFTimeInterval? = nil) {
        guard !layers.isEmpty else { return }
        let hide = CABasicAnimation("opacity", from: 0, to: 0)
        if let safety {
            hide.duration = safety
            hide.timingFunction = CAMediaTimingFunction(name: .linear)
            hide.fillMode = .removed
        } else {
            hide.duration = 1
            hide.isRemovedOnCompletion = false
            hide.fillMode = .both
        }
        for layer in layers { layer.add(hide, forKey: key) }
    }

    public static func show(_ layers: [CALayer], key: String) {
        for layer in layers { layer.removeAnimation(forKey: key) }
    }
}

extension LoomView {
    public static let viewportSlidePrefix = "loom.viewportSlide."

    public func slideViewport(by offset: CGFloat, duration: Double, timing: CAMediaTimingFunction) {
        guard offset != 0, let layer else { return }
        let start = CACurrentMediaTime()
        let animation = LoomRowMotion.slide(from: CGPoint(x: 0, y: offset), duration: duration, timing: timing)
        animation.beginTime = layer.convertTime(start, from: nil)
        layer.add(animation, forKey: Self.viewportSlidePrefix + String(start))
        for case let follower as LoomHost in viewportFollowers.allObjects { copyViewportSlides(to: follower) }
    }

    public func followViewportSlides(_ follower: LoomHost) {
        viewportFollowers.add(follower)
        copyViewportSlides(to: follower)
    }

    public func stopFollowingViewportSlides(_ follower: LoomHost) { viewportFollowers.remove(follower) }

    private func copyViewportSlides(to follower: LoomHost) {
        guard let source = layer, let destination = follower.hostLayer else { return }
        for key in source.animationKeys() ?? [] where key.hasPrefix(Self.viewportSlidePrefix) {
            guard destination.animation(forKey: key) == nil, let animation = source.animation(forKey: key)?.copy() as? CAAnimation else { continue }
            animation.beginTime = destination.convertTime(animation.beginTime, from: source)
            destination.add(animation, forKey: key)
        }
    }
}

extension LoomBlur {
    static func animate(_ l: LoomLayer, _ a: CAAnimation, key: String) {
        a.delegate = LoomAnimationCompletion { [weak l] finished in
            guard finished, let l, l.superlayer != nil, l.hasFilters,
                  l.animation(forKey: animationKey) == nil, l.animation(forKey: keyframeKey) == nil else { return }
            if radius(l) == 0 { remove(l) }
        }
        l.add(a, forKey: key)
    }
}

protocol LoomTransitionHost: LoomEffectHost {
    var pendingSinks: [(LoomLayer, String)] { get set }
    static func entrance(_ track: LoomEntranceTrack, timing: CAMediaTimingFunction) -> CAAnimation
}

extension LoomTransitionHost {
    func appearBlur(_ l: LoomLayer, side: LoomTransition.Side, duration: Double, timing: CAMediaTimingFunction) {
        guard let track = LoomEntranceTrack.enteringBlur(side, duration: duration, limit: LoomLimits.of(trust).blur, own: l.hasFilters ? LoomBlur.radius(l) : 0) else { return }
        if !l.hasFilters { LoomBlur.install(l, radius: 0) }
        LoomBlur.animate(l, Self.entrance(track, timing: timing), key: LoomBlur.animationKey)
    }

    func exitBlur(_ l: LoomLayer, side: LoomTransition.Side, duration: Double, timing: CAMediaTimingFunction) {
        guard let track = LoomEntranceTrack.leavingBlur(side, duration: duration, limit: LoomLimits.of(trust).blur, shown: l.hasFilters ? LoomBlur.shownRadius(l) : 0) else { return }
        if !l.hasFilters { LoomBlur.install(l, radius: 0) }
        l.add(Self.entrance(track, timing: timing), forKey: LoomBlur.animationKey)
    }
}

public enum LoomLayerProperty: String {
    case position, bounds, transform, sublayerTransform, opacity, contents, backgroundColor
    case cornerRadius, borderWidth, borderColor, shadowOpacity, shadowRadius, shadowOffset, shadowColor, shadowPath
}

public extension LoomCurve {
    static func update(_ layer: CALayer, properties: [LoomLayerProperty], curve: LoomCurve?, changes: () -> Void) {
        update([(layer, properties)], curve: curve, changes: changes)
    }

    internal static func update(_ layers: [(CALayer, [LoomLayerProperty])], curve: LoomCurve?, changes: () -> Void) {
        LoomLayerTransaction.begin(animated: false)
        defer { LoomLayerTransaction.commit() }
        guard let curve, curve.duration > 0, curve.duration.isFinite else {
            changes()
            for (layer, properties) in layers {
                for property in properties { layer.removeAnimation(forKey: property.rawValue) }
            }
            return
        }
        var values: [(CALayer, String, NSObject?, NSObject?)] = []
        for (layer, properties) in layers {
            let shown = layer.presentation() ?? layer
            for property in properties {
                let key = property.rawValue
                let model = layer.value(forKey: key) as? NSObject
                values.append((layer, key, model, shown === layer ? model : shown.value(forKey: key) as? NSObject))
            }
        }
        changes()
        for (layer, key, model, from) in values {
            let to = layer.value(forKey: key) as? NSObject
            guard model != to else { continue }
            guard from != to else { layer.removeAnimation(forKey: key); continue }
            layer.add(curve.animation(keyPath: key, from: from, to: to), forKey: key)
        }
    }

    static func place(_ layer: CALayer, in frame: CGRect, curve: LoomCurve?) {
        update(layer, properties: [.position, .bounds], curve: curve) { layer.frame = frame }
    }
}

protocol LoomPlaybackHost: LoomEffectHost {
    var mediaOwnerView: LoomHost? { get }
    var presentations: [ObjectIdentifier: LoomHostedPresentation] { get }
    func presentationHost(for element: Element) -> LoomPresentationHost?
}

extension LoomPlaybackHost {
    func rehostMedia(under root: CALayer) {
        let host = mediaOwnerView, view = host?.appKitView
        var stack: [CALayer] = [root]
        while let layer = stack.popLast() {
            if let l = layer as? LoomLayer, let h = l.hosted, h.layer.superlayer === l { h.mount(in: host) }
            if let text = layer as? TextLayer { text.rehostEmoji(in: view) }
            if let sublayers = layer.sublayers { stack.append(contentsOf: sublayers) }
        }
    }

    func playbackPresentation(for layer: LoomLayer) -> CALayer? {
        guard !presentations.isEmpty, let element = layer.owner, let host = presentationHost(for: element),
              let window = hostView?.owningWindow, host.window === window else { return nil }
        return host.layer
    }

    static func attachedScrollContent(_ l: CALayer, to root: CALayer) -> CALayer? {
        LoomHostedPlayback.attachedContent(of: l, to: root, parent: { $0.superlayer }, isHidden: { $0.isHidden }, isContent: { ScrollLayer.holding($0) != nil })
    }
}
