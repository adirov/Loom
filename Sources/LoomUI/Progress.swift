import LoomGeometry
import LoomCore

struct RadialPaint: Hashable {
    var diameter: CGFloat
    var scale: CGFloat
    var imageScale: CGFloat = 2
    var background: CGColor?
    var foreground: CGColor
    var lineWidth: CGFloat
    var twist: Bool
    var clockwise: Bool
    var cutout: Bool
    var cancelIcon: CGImage?
    var iconOffset: CGPoint
    var badge: CGRect?

    var blend: CGBlendMode { cutout ? .clear : .normal }

    func fading(_ alpha: CGFloat) -> CGBlendMode { alpha < 1 && cutout ? .destinationOut : blend }

    func focus(_ image: CGImage) -> CGRect {
        let factor = max(1, imageScale)
        return RadialProgressGlyphGeometry.iconFrame(diameter: diameter, size: CGSize(width: CGFloat(image.width) / factor, height: CGFloat(image.height) / factor), offset: iconOffset)
    }
}

enum RadialRaster {
    enum Part: Hashable { case body(RadialBodyKey, ObjectIdentifier?, ObjectIdentifier?), ring(RadialRingKey), cut(RadialRingKey) }
    struct Key: Hashable {
        let paint: RadialPaint
        let part: Part
    }

    static let cache = LoomImageCache<Key>(byteLimit: LoomProgressControlPlan.cacheByteLimit, countLimit: LoomProgressControlPlan.cacheCountLimit)

    static func make(_ p: RadialPaint, _ draw: (CGContext) -> Void) -> CGImage? {
        let d = p.diameter
        guard let (width, height) = LoomRuntimeLimits.bitmap(width: d, height: d, scale: p.scale) else { return nil }
        return LoomBitmap.draw(width: width, height: height, space: LoomRasterSpace.sRGB, reuses: width <= 128) { ctx in
            ctx.scaleBy(x: p.scale, y: p.scale)
            ctx.translateBy(x: 0, y: d)
            ctx.scaleBy(x: 1, y: -1)
            draw(ctx)
        }
    }

    static func isEmpty(_ p: RadialPaint, _ part: Part) -> Bool {
        if case let .ring(r) = part { return LoomProgressControlPlan.isEmptyRingPart(alpha: r.alpha, cutout: p.cutout, hasBadge: p.badge != nil) }
        return false
    }

    static func draw(_ ctx: CGContext, _ p: RadialPaint, _ part: Part, icon: (String) -> CGImage?) {
        switch part {
        case let .body(k, _, _):
            body(ctx, p, k, icon: icon)
        case let .ring(r):
            if LoomProgressControlPlan.shouldDrawRing(alpha: r.alpha, cutout: p.cutout) { ring(ctx, p, alpha: r.alpha, progress: r.progress) }
            clearBadge(ctx, p)
        case let .cut(r):
            ctx.setFillColor(LoomTheme.rgb(0))
            ctx.fill(CGRect(x: 0, y: 0, width: p.diameter, height: p.diameter))
            if r.alpha > 0 { ring(ctx, p, alpha: r.alpha, progress: r.progress) }
        }
    }

    static func image(_ p: RadialPaint, _ part: Part, cached: Bool, icon: (String) -> CGImage?) -> CGImage? {
        let key = Key(paint: p, part: part)
        if cached, let hit = cache.get(key) { return hit }
        let made = isEmpty(p, part) ? nil : make(p) { draw($0, p, part, icon: icon) }
        if cached { cache.set(key, made) }
        return made
    }

    static func clearBadge(_ ctx: CGContext, _ p: RadialPaint) {
        guard let badge = p.badge else { return }
        ctx.saveGState()
        ctx.addPath(CGPath(ellipseIn: badge, transform: nil))
        ctx.clip()
        ctx.clear(badge)
        ctx.restoreGState()
    }

    static func ring(_ ctx: CGContext, _ p: RadialPaint, alpha: CGFloat, progress: CGFloat) {
        let alpha = LoomProgressControlPlan.clampedAlpha(alpha)
        let d = p.diameter
        ctx.saveGState()
        ctx.setBlendMode(p.fading(alpha))
        ctx.setAlpha(alpha)
        ctx.setStrokeColor(p.foreground)
        let pathDiameter = RadialProgressGlyphGeometry.ringPathDiameter(diameter: d, lineWidth: p.lineWidth, twist: p.twist)
        ctx.addArc(center: CGPoint(x: d / 2, y: LoomProgressControlPlan.ringCenterY(diameter: d, scale: p.scale)), radius: pathDiameter / 2, startAngle: 2 * .pi * progress - .pi / 2, endAngle: -.pi / 2, clockwise: p.clockwise)
        ctx.setLineWidth(p.lineWidth)
        ctx.setLineCap(.round)
        ctx.strokePath()
        ctx.restoreGState()
    }

    static func body(_ ctx: CGContext, _ p: RadialPaint, _ k: RadialBodyKey, icon: (String) -> CGImage?) {
        let d = p.diameter
        if let back = p.background {
            ctx.setFillColor(back)
            ctx.fillEllipse(in: CGRect(x: 0, y: 0, width: d, height: d))
        }
        for mark in k.marks(diameter: d, lineWidth: p.lineWidth, twist: p.twist, scale: p.scale, hasCancelIcon: p.cancelIcon != nil, minStemLength: LoomProgressControlPlan.minStemLength) {
            ctx.saveGState()
            if mark.alpha < 1 { ctx.setAlpha(mark.alpha) }
            if LoomProgressControlPlan.shouldScaleAroundCenter(scale: mark.scale) {
                ctx.translateBy(x: d / 2, y: d / 2)
                ctx.scaleBy(x: mark.scale, y: mark.scale)
                ctx.translateBy(x: -d / 2, y: -d / 2)
            }
            draw(ctx, p, mark.drawing, blend: p.fading(mark.alpha), icon: icon)
            ctx.restoreGState()
        }
        clearBadge(ctx, p)
    }

    static func iconImage(_ ctx: CGContext, _ image: CGImage, in f: CGRect, blend: CGBlendMode) {
        if blend == .clear {
            ctx.clip(to: f, mask: image)
            ctx.clear(f)
        } else if blend == .destinationOut {
            ctx.clip(to: f, mask: image)
            ctx.setBlendMode(blend)
            ctx.setFillColor(LoomTheme.rgb(0))
            ctx.fill(f)
        } else {
            ctx.setBlendMode(blend)
            ctx.draw(image, in: f)
        }
    }

    static func draw(_ ctx: CGContext, _ p: RadialPaint, _ drawing: RadialGlyphDrawing, blend: CGBlendMode, icon: (String) -> CGImage?) {
        switch drawing {
        case .none:
            break
        case let .strokes(lines, width):
            ctx.setBlendMode(blend)
            ctx.setStrokeColor(p.foreground)
            ctx.setLineWidth(width)
            ctx.setLineCap(.round)
            ctx.setLineJoin(.round)
            for line in lines { ctx.addLines(between: line.map(\.cgPoint)) }
            ctx.strokePath()
        case let .play(origin, scale):
            ctx.setFillColor(p.foreground)
            ctx.setBlendMode(blend)
            let size = RadialProgressPlayShape.size
            ctx.translateBy(x: origin.x, y: origin.y)
            if scale != 1 {
                ctx.translateBy(x: size.width / 2, y: size.height / 2)
                ctx.scaleBy(x: scale, y: scale)
                ctx.translateBy(x: -size.width / 2, y: -size.height / 2)
            }
            ctx.move(to: RadialProgressPlayShape.start.cgPoint)
            for step in RadialProgressPlayShape.steps {
                switch step {
                case let .line(to: point): ctx.addLine(to: point.cgPoint)
                case let .curve(to: point, control1: a, control2: b): ctx.addCurve(to: point.cgPoint, control1: a.cgPoint, control2: b.cgPoint)
                }
            }
            ctx.fillPath()
        case let .icon(name):
            if let image = icon(name) { iconImage(ctx, image, in: p.focus(image), blend: blend) }
        case .cancelIcon:
            if let image = p.cancelIcon { iconImage(ctx, image, in: p.focus(image), blend: blend) }
        }
    }
}

final class RadialPartLayer: CALayer {
    weak var owner: RadialProgressLayer?
    var part: RadialRaster.Part?
    var drawn = false

    override func display() {
        guard let owner = owner, let p = owner.paint, let part = part else { return }
        contents = RadialRaster.image(p, part, cached: false, icon: { [weak owner] in owner?.images?($0) })
    }
}

final class RadialTicker {
    private static var key = 0
    static let viewportMargin: CGFloat = 64
    private let registry = LoomRadialTickerRegistry<RadialProgressLayer>()
    private weak var view: LoomView?

    static func ticker(for view: LoomView) -> RadialTicker? { objc_getAssociatedObject(view, &key) as? RadialTicker }

    static func add(_ layer: RadialProgressLayer, view: LoomView) -> RadialTicker {
        let ticker: RadialTicker
        if let t = RadialTicker.ticker(for: view) {
            ticker = t
        } else {
            ticker = RadialTicker()
            ticker.view = view
            objc_setAssociatedObject(view, &key, ticker, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        }
        ticker.registry.add(layer) {
            view.loomFrames(maxFps: 0) { [weak ticker] _ in ticker?.tick() }
        }
        return ticker
    }

    func remove(_ layer: RadialProgressLayer) {
        registry.remove(layer)
    }

    private func tick() {
        let view = self.view
        let viewport = view?.visibleRect.insetBy(dx: -RadialTicker.viewportMargin, dy: -RadialTicker.viewportMargin)
        registry.tick { layers in
            LoomLayerTransaction.begin(animated: false)
            for l in layers where !l.waits(outside: viewport, of: view?.layer) { l.tick() }
            LoomLayerTransaction.commit()
        }
    }
}

final class RadialProgressLayer: LoomLayer {
    static let noActions: [String: CAAction] = ["position": NSNull(), "bounds": NSNull(), "opacity": NSNull(), "transform": NSNull(), "contents": NSNull(), "hidden": NSNull(), "frame": NSNull(), "anchorPoint": NSNull(), "sublayers": NSNull(), "mask": NSNull(), "contentsScale": NSNull(), "onOrderIn": NSNull(), "onOrderOut": NSNull()]
    static var reduceMotion: () -> Bool = { LoomMotionPreferences.reduceMotion }

    let body = RadialPartLayer()
    let arc = RadialPartLayer()
    let cut = RadialPartLayer()
    var model = RadialProgressModel()
    private var requests = RadialRequests<RadialPaint>()
    var paint: RadialPaint? { requests.paint }
    var images: ((String) -> CGImage?)?
    private(set) var spin = RadialSpinState()
    var horizon: CFTimeInterval = 0
    var box = CGRect.zero
    private weak var ticker: RadialTicker?
    private weak var hostView: LoomView?
    private var retryPending = false
    private(set) var ticks = 0

    override func commonInit() {
        super.commonInit()
        for l in [body, arc, cut] { l.actions = RadialProgressLayer.noActions; l.owner = self }
        addSublayer(body); addSublayer(arc)
    }

    deinit { ticker?.remove(self) }

    var isTicking: Bool { ticker != nil }

    func reset() {
        stopTicking()
        requests = RadialRequests(); model = RadialProgressModel(); spin = RadialSpinState()
        horizon = 0; box = .zero
        for l in [body, arc, cut] { l.removeAllAnimations(); l.contents = nil; l.part = nil }
        arc.opacity = 1; body.mask = nil; images = nil
    }

    override func configure(_ e: Element, theme: LoomTheme) {
        let s = e.style
        images = theme.images
        model.finishRingFadeOnUpdate = s.finishRingFadeOnUpdate
        let state = RadialState(s.text, icon: s.image, progress: s.progress ?? s.value, force: s.force)
        apply(state, named: [s.text, s.image], paint: makePaint(s, theme: theme, diameter: bounds.width), animated: s.animated, updateID: s.progressUpdateID)
    }

    func apply(_ state: RadialState, named names: [String], paint next: RadialPaint, animated: Bool, updateID: Int? = nil) {
        let change = requests.apply(state, named: names, updateID: updateID, paint: next, animated: animated)
        guard change != .none else { return }
        model.lineWidth = next.lineWidth
        model.twist = next.twist
        model.clockwise = next.clockwise
        model.hasCancelIcon = next.cancelIcon != nil
        if case let .show(animated) = change { update(state, animated: animated) } else { update(model.state, animated: false, relayout: true) }
    }

    func makePaint(_ s: ElementStyle, theme: LoomTheme, diameter: CGFloat) -> RadialPaint {
        let scale = max(1, contentsScale)
        return RadialPaint(diameter: diameter, scale: scale, imageScale: theme.resolvedImageScale(fallback: scale), background: theme.colorOrNil(s.background), foreground: theme.color(s.foreground ?? s.tint, default: "white"), lineWidth: s.lineWidth ?? 2, twist: s.twist, clockwise: s.clockwise, cutout: s.cutout, cancelIcon: s.cancelIcon.isEmpty ? nil : theme.images?(s.cancelIcon), iconOffset: s.iconOffset, badge: s.badge)
    }

    override func layoutContent() {
        guard requests.isConfigured, var p = paint, p.diameter != bounds.width || p.scale != max(1, contentsScale) else { return }
        p.diameter = bounds.width
        p.scale = max(1, contentsScale)
        requests.paint = p
        update(model.state, animated: false, relayout: true)
    }

    func now() -> CFTimeInterval { convertTime(CACurrentMediaTime(), from: nil) }

    func update(_ state: RadialState, animated: Bool, relayout: Bool = false) {
        guard let p = paint else { return }
        model.diameter = p.diameter
        model.scale = p.scale
        let time = now()
        if relayout {
            model.advance(to: time)
        } else {
            model.set(state, animated: animated, at: time, reduceMotion: animated && RadialProgressLayer.reduceMotion())
        }
        horizon = model.horizon
        LoomLayerTransaction.begin(animated: false)
        let frame = RadialProgressPresentationPolicy.layerFrame(diameter: p.diameter)
        if RadialProgressPresentationPolicy.needsLayerReset(frame: frame, currentBox: box, relayout: relayout) {
            box = frame
            for l in [body, arc, cut] {
                l.contentsScale = p.scale
                l.frame = frame
                l.part = nil
            }
        }
        let frames = model.frames(from: time)
        if p.cutout {
            arc.contents = nil
            arc.part = nil
            if body.mask == nil, frames.contains(where: { $0.ring.alpha > 0 }) {
                let part = RadialRaster.Part.cut(frames[0].ring)
                cut.part = part
                cut.drawn = false
                cut.contents = RadialRaster.image(p, part, cached: true, icon: { _ in nil })
                body.mask = cut
            }
        } else if body.mask != nil {
            body.mask = nil
            cut.contents = nil
            cut.part = nil
        }
        applyRotation(frames, to: p.cutout ? cut : arc)
        let animating = horizon > time && !relayout
        if animating && animated && body.part != nil {
            LoomLayerTransaction.commit()
            startTicking()
            return
        }
        displayFrame(at: time)
        LoomLayerTransaction.commit()
        if horizon > time { startTicking() } else { stopTicking() }
    }

    func iconID(_ c: RadialFrame.Content?) -> ObjectIdentifier? {
        guard case let .glyph(.icon(name)) = c, let image = images?(name) else { return nil }
        return ObjectIdentifier(image)
    }

    func draw(at time: CFTimeInterval) {
        guard let p = paint else { return }
        let f = model.frame(at: time), resting = RadialProgressPresentationPolicy.isResting(time: time, horizon: horizon)
        let step = 0.5 / max(1, .pi * RadialProgressGlyphGeometry.ringPathDiameter(diameter: p.diameter, lineWidth: p.lineWidth, twist: p.twist) * p.scale)
        func same(_ a: RadialRaster.Part?, _ b: RadialRaster.Part) -> Bool {
            if a == b { return true }
            guard !resting else { return false }
            switch (a, b) {
            case let (.ring(x)?, .ring(y)), let (.cut(x)?, .cut(y)): return x.alpha == y.alpha && abs(x.progress - y.progress) < step
            default: return false
            }
        }
        func show(_ layer: RadialPartLayer, _ part: RadialRaster.Part) {
            switch RadialProgressPresentationPolicy.partDisplayDecision(isSamePart: same(layer.part, part), isFirst: layer.part == nil, resting: resting, wasDrawn: layer.drawn) {
            case .skip: return
            case let .renderImmediate(cached, nextDrawn):
                layer.part = part; layer.drawn = nextDrawn
                layer.contents = RadialRaster.image(p, part, cached: cached, icon: { [images] in images?($0) })
            case .setNeedsDisplay:
                layer.part = part; layer.setNeedsDisplay()
            }
        }
        show(body, .body(f.body, iconID(f.content), iconID(f.old)))
        switch RadialRingPicture(f.ring, cutout: p.cutout, masked: body.mask != nil, resting: resting) {
        case let .arc(ring, opacity):
            show(arc, .ring(ring))
            if arc.opacity != Float(opacity) { arc.opacity = Float(opacity) }
        case let .cut(ring):
            show(cut, .cut(ring))
            if body.mask !== cut { body.mask = cut }
        case .uncut:
            body.mask = nil; cut.part = nil; cut.contents = nil
        case .unchanged: break
        }
    }

    private func displayFrame(at time: CFTimeInterval) {
        draw(at: time); body.displayIfNeeded(); arc.displayIfNeeded(); cut.displayIfNeeded()
    }

    func tick(at time: CFTimeInterval? = nil) {
        ticks += 1
        let plan = RadialProgressPresentationPolicy.tickPlan(time: time ?? now(), horizon: horizon,
                                                             finiteSpinShown: spin.shown?.duration.isFinite == true)
        displayFrame(at: plan.displayTime)
        if plan.shouldStop {
            stopTicking()
            if plan.clearsFiniteSpin {
                arc.removeAnimation(forKey: "rotation")
                cut.removeAnimation(forKey: "rotation")
                spin = RadialSpinState()
            }
        }
    }

    func waits(outside viewport: CGRect?, of root: CALayer?) -> Bool {
        guard let viewport, let root else { return false }
        return RadialProgressPresentationPolicy.waitsOutsideViewport(now: now(), horizon: horizon,
                                                                     isInsideRoot: isDescendant(of: root),
                                                                     frameInRoot: convert(bounds, to: root),
                                                                     viewport: viewport)
    }

    func startTicking() {
        guard ticker == nil else { return }
        if let view = hostView, view.layer.map({ isDescendant(of: $0) }) == true {
            ticker = RadialTicker.add(self, view: view)
            return
        }
        var host: CALayer? = superlayer
        while let l = host, !((l.delegate as AnyObject?) is LoomView) { host = l.superlayer }
        guard let view = (host?.delegate as AnyObject?) as? LoomView else {
            guard !retryPending else { return }
            retryPending = true
            DispatchQueue.main.async { [weak self] in
                guard let self = self else { return }
                self.retryPending = false
                if self.horizon > self.now() { self.startTicking() } else { self.tick() }
            }
            return
        }
        hostView = view
        ticker = RadialTicker.add(self, view: view)
    }

    func reviveRotation() {
        guard requests.isConfigured, let p = paint, spin.shown != nil else { return }
        applyRotation(model.frames(from: now()), to: p.cutout ? cut : arc)
    }

    func stopTicking() {
        guard let t = ticker else { return }
        ticker = nil
        t.remove(self)
    }

    private func applyRotation(_ frames: [RadialFrame], to target: CALayer) {
        (target === arc ? cut : arc).removeAnimation(forKey: "rotation")
        let change = spin.change(to: RadialSpin(frames), isTurning: target.animation(forKey: "rotation") != nil)
        if change == .keep { return }
        target.removeAnimation(forKey: "rotation")
        guard case let .turn(spin) = change else { return }
        let a = CABasicAnimation("transform.rotation.z", from: spin.from, to: spin.from + 2 * .pi, seconds: RadialSpin.turn)
        a.beginTime = spin.begin
        if spin.duration.isFinite { a.repeatDuration = spin.duration } else { a.repeatCount = .infinity }
        a.timingFunction = CAMediaTimingFunction(name: .linear)
        a.isRemovedOnCompletion = true
        target.add(a, forKey: "rotation")
    }
}

final class InfiniteProgressLayer: LoomLayer {
    static let noActions: [String: CAAction] = ["position": NSNull(), "bounds": NSNull(), "path": NSNull(), "opacity": NSNull(), "transform": NSNull(), "strokeEnd": NSNull(), "strokeStart": NSNull(), "lineWidth": NSNull(), "strokeColor": NSNull(), "fillColor": NSNull(), "contentsScale": NSNull(), "hidden": NSNull(), "frame": NSNull(), "onOrderIn": NSNull(), "onOrderOut": NSNull()]
    static let ease = CAMediaTimingFunction(name: .easeInEaseOut)
    let shape = CAShapeLayer()
    private var motion = InfiniteProgressMotion()
    private var laidOut: (size: CGSize, ring: InfiniteProgressRing, scale: CGFloat)?

    override func commonInit() {
        super.commonInit()
        shape.fillColor = nil
        shape.lineCap = .round
        shape.strokeStart = 0
        shape.strokeEnd = 0
        shape.actions = InfiniteProgressLayer.noActions
        addSublayer(shape)
    }

    func revive() {
        guard motion.isStarted, shape.animation(forKey: "progressRotation") == nil else { return }
        startRotation()
        if motion.style.progress == nil { updateProgress() }
    }

    func reset() {
        shape.removeAllAnimations()
        laidOut = nil
        motion = InfiniteProgressMotion()
    }

    override func configure(_ e: Element, theme: LoomTheme) {
        let s = e.style
        let color = theme.color(s.foreground ?? s.tint, default: "accent")
        if shape.strokeColor != color { shape.strokeColor = color }
        let change = motion.apply(InfiniteProgressMotion.Style(progress: s.progress, lineWidth: s.lineWidth, inset: s.inset))
        guard change != .none else { return }
        layoutContent()
        if change == .started { startRotation() }
        updateProgress()
    }

    override func layoutContent() {
        let ring = InfiniteProgressRing(size: bounds.size, style: motion.style)
        if let l = laidOut, l == (bounds.size, ring, contentsScale) { return }
        laidOut = (bounds.size, ring, contentsScale)
        LoomLayerTransaction.begin(animated: false)
        shape.contentsScale = max(1, contentsScale)
        shape.frame = bounds
        let path = CGMutablePath()
        path.addArc(center: ring.center, radius: ring.radius, startAngle: -.pi / 2, endAngle: -.pi / 2 + 2 * .pi, clockwise: false)
        shape.lineWidth = ring.lineWidth
        shape.path = path
        LoomLayerTransaction.commit()
    }

    private func startRotation() {
        let a = Self.animation(.turn)
        a.repeatCount = .infinity
        a.timingFunction = CAMediaTimingFunction(name: .linear)
        a.beginTime = convertTime(CACurrentMediaTime(), from: nil)
        shape.add(a, forKey: "progressRotation")
    }

    private static func animation(_ track: InfiniteProgressTrack) -> CABasicAnimation {
        let a = CABasicAnimation(track.property.rawValue, from: track.from, to: track.to, seconds: track.duration)
        a.beginTime = track.begin
        a.fillMode = track.rest == .after ? .forwards : track.rest == .before ? .backwards : .removed
        return a
    }

    private func updateProgress() {
        let now = convertTime(CACurrentMediaTime(), from: nil)
        if let sweep = motion.sweep(at: now, moving: shape.animation(forKey: "progressDeterminate") != nil) {
            shape.removeAnimation(forKey: "progressIndefinite")
            shape.strokeStart = 0
            shape.strokeEnd = sweep.to
            let a = CABasicAnimation("strokeEnd", from: sweep.from, to: sweep.to, seconds: sweep.duration, curve: InfiniteProgressLayer.ease)
            shape.add(a, forKey: "progressDeterminate")
        } else {
            shape.removeAnimation(forKey: "progressDeterminate")
            guard shape.animation(forKey: "progressIndefinite") == nil else { return }
            shape.strokeStart = 0
            shape.strokeEnd = 0
            let group = CAAnimationGroup()
            group.animations = [Self.animation(.grow), Self.animation(.shrink)]
            group.duration = InfiniteProgressTrack.cycle
            group.repeatCount = .infinity
            group.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
            group.beginTime = now
            shape.add(group, forKey: "progressIndefinite")
        }
    }
}
