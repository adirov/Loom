import LoomCore

final class PieChartLayer: LoomLayer {
    typealias State = PieChartState<CGColor, LoomCoreTextBackend.Label, CGImage>
    typealias Model = State.Model

    final class Section: CALayer {
        let shape = CAShapeLayer()
        let gradient = CAGradientLayer()
        let stroke = CAShapeLayer()
        let label = CALayer()
        var state = PieChartSectionState<CGColor, CGImage>()
        var particleBox: CALayer?

        override init(layer: Any) { super.init(layer: layer) }
        required init?(coder: NSCoder) { nil }

        override init() {
            super.init()
            delegate = LoomActionlessDelegate.shared
            for l in [shape, gradient, stroke, label] as [CALayer] { l.delegate = LoomActionlessDelegate.shared }
            shape.fillColor = CGColor(gray: 1, alpha: 1)
            gradient.type = .radial
            gradient.startPoint = CGPoint(x: 0.5, y: 0.5)
            gradient.endPoint = CGPoint(x: 1, y: 1)
            gradient.locations = PieChartShade.stops.map { NSNumber(value: $0.place) }
            stroke.fillColor = nil
            stroke.lineCap = .round
            mask = shape
            addSublayer(gradient)
            addSublayer(stroke)
            addSublayer(label)
        }

        func update(color c: CGColor, size: CGSize, path: CGPath, strokePath: CGPath, strokeColor: CGColor, strokeWidth: CGFloat, scale: CGFloat) {
            let bounds = CGRect(origin: .zero, size: size)
            if shape.frame != bounds {
                shape.frame = bounds
                gradient.frame = bounds
                stroke.frame = bounds
            }
            for l in [shape, gradient, stroke] as [CALayer] where l.contentsScale != scale { l.contentsScale = scale }
            stroke.path = strokePath
            if stroke.strokeColor != strokeColor { stroke.strokeColor = strokeColor }
            if stroke.lineWidth != strokeWidth { stroke.lineWidth = strokeWidth }
            if state.recolors(c) {
                let n = LoomTheme.deviceRGB(c) ?? CGColor(gray: 1, alpha: 1)
                let darker = LoomTheme.brightness(n, PieChartShade.brightness) ?? n
                gradient.colors = PieChartShade.stops.map { $0.amount > 0 ? darker : n }
            }
            shape.path = path
        }

        func updateLabel(_ text: String?, fontSize: CGFloat, color: CGColor, center: CGPoint, scale: CGFloat, space: CGColorSpace) {
            guard let text = text else {
                if !label.isHidden { label.isHidden = true }
                return
            }
            if label.isHidden { label.isHidden = false }
            if state.redrawsLabel(.init(text: text, fontSize: fontSize, color: color, scale: scale)) {
                let image = PieChartText.labelImage(text, size: fontSize, color: color, scale: scale, space: space)
                label.bounds = CGRect(origin: .zero, size: image.size)
                label.contents = image.image
            }
            label.position = center
        }

        func updateParticles(_ image: CGImage?, imageScale: CGFloat, frozen: Bool) {
            let factor = PieChartSectionPlan.particleScale(imageScale)
            let change = state.showParticles(image, scale: factor)
            guard change == .show, let image else {
                if change == .remove {
                    particleBox?.removeFromSuperlayer()
                    particleBox = nil
                }
                if let particleBox { SpoilerDust.freeze(particleBox, frozen) }
                return
            }
            let box: CALayer
            if let existing = particleBox {
                box = existing
            } else {
                let r = CAReplicatorLayer()
                r.delegate = LoomActionlessDelegate.shared
                r.frame = CGRect(x: 0, y: 0, width: 200, height: 200)
                r.instanceCount = PieChartParticles.instances
                r.instanceTransform = CATransform3DMakeRotation(PieChartSectionPlan.replicatorAngle(instances: PieChartParticles.instances), 0, 0, 1)
                r.instanceDelay = PieChartParticles.delay
                insertSublayer(r, above: gradient)
                particleBox = r
                box = r
                let begin = r.convertTime(CACurrentMediaTime(), from: nil) - PieChartParticles.lead
                for track in PieChartParticles.tracks {
                    let p = LoomActionlessDelegate.layer()
                    r.addSublayer(p)
                    PieChartParticles.animate(p, track, begin: begin)
                }
            }
            let size = PieChartSectionPlan.particleSize(pixelWidth: image.width, pixelHeight: image.height, imageScale: factor)
            for p in box.sublayers ?? [] {
                p.contents = image
                p.bounds = CGRect(origin: .zero, size: size)
            }
            SpoilerDust.freeze(box, frozen)
        }
    }

    static let noActions: [String: CAAction] = ["position": NSNull(), "bounds": NSNull(), "opacity": NSNull(), "transform": NSNull(), "contents": NSNull(), "hidden": NSNull(), "frame": NSNull(), "anchorPoint": NSNull(), "sublayers": NSNull(), "mask": NSNull(), "contentsScale": NSNull(), "onOrderIn": NSNull(), "onOrderOut": NSNull(), "path": NSNull(), "colors": NSNull(), "strokeColor": NSNull(), "lineWidth": NSNull(), "fillColor": NSNull()]

    private let chart = LoomActionlessDelegate.layer()
    let total = CounterLayer()
    private var sections: [String: Section] = [:]
    private(set) var state = State()
    private var pointer: CGPoint?
    private var drawn: (Model, CGSize, CGFloat)?
    private var totalKey: (String, CGFloat)?
    private var totalBox: CounterBox?

    override func commonInit() {
        super.commonInit()
        total.actions = PieChartLayer.noActions
        total.clip.masksToBounds = true
        addSublayer(chart)
        addSublayer(total)
    }

    func reset() {
        stopTicking()
        state = State()
        pointer = nil
        tooltip?.removeFromSuperlayer()
        leaving?.removeFromSuperlayer()
        (tooltip, leaving) = (nil, nil)
        for s in sections.values { s.removeFromSuperlayer() }
        sections = [:]
        (drawn, totalKey) = (nil, nil)
        total.reset()
    }

    override func configure(_ e: Element, theme: LoomTheme) {
        let model = Model(style: e.style, dark: theme.isDark, particleScale: theme.resolvedImageScale(fallback: max(1, contentsScale)),
                          color: { theme.color($0, default: $1) }, badge: { PieChartText.badge($0, theme: theme) }, particle: { theme.images?($0) })
        advance(to: model)
    }

    override func layoutContent() { advance() }

    func hover(_ point: CGPoint?) {
        pointer = point
        advance()
    }

    func click(at point: CGPoint) -> String? {
        let id = state.click(at: point)
        advance()
        return id
    }

    func tick(at time: CFTimeInterval) { advance(at: time) }

    static var reduceMotion: () -> Bool = { LoomMotionPreferences.reduceMotion }

    private var frameGeneration = 0
    private var stopFrames: (() -> Void)?

    private func advance(to model: Model? = nil, at time: CFTimeInterval? = nil, finish: Bool = false) {
        let now = time ?? convertTime(CACurrentMediaTime(), from: nil)
        state.update(model: model ?? state.model, size: bounds.size, pointer: pointer, still: finish || PieChartLayer.reduceMotion(), at: now)
        let isHidden = state.isMoving(at: now) && (finish || !isOnScreen)
        if isHidden { state.finishHover(at: now) }
        let isMoving = state.isMoving(at: now)
        if time == nil || !isHidden || !isMoving { redraw(at: now) }
        if isMoving { startTicking() } else { stopTicking() }
    }

    var isOnScreen: Bool {
        var root: CALayer = self
        while let s = root.superlayer {
            if s.masksToBounds, !s.bounds.intersects(convert(bounds, to: s)) { return false }
            root = s
        }
        return root.bounds.intersects(convert(bounds, to: root))
    }

    private var frameHost: LoomView? {
        var host: CALayer? = superlayer
        while let l = host, !((l.delegate as AnyObject?) is LoomView) { host = l.superlayer }
        return host?.delegate as? LoomView
    }

    private func startTicking() {
        guard stopFrames == nil else { return }
        guard let view = frameHost else {
            frameGeneration += 1
            let generation = frameGeneration
            DispatchQueue.main.async { [weak self] in
                guard let self = self, self.frameGeneration == generation else { return }
                self.advance(finish: self.frameHost == nil)
            }
            return
        }
        stopFrames = view.loomFrames(maxFps: 0) { [weak self] _ in
            guard let self = self else { return }
            self.tick(at: self.convertTime(CACurrentMediaTime(), from: nil))
        }
    }

    private func stopTicking() {
        frameGeneration += 1
        stopFrames?()
        stopFrames = nil
    }

    var isTicking: Bool { stopFrames != nil }

    deinit {
        stopFrames?()
    }

    private func redraw(at now: CFTimeInterval) {
        let size = bounds.size, scale = max(1, contentsScale), isNew = drawn.map { $0 != (state.model, size, scale) } ?? true
        drawn = (state.model, size, scale)
        LoomLayerTransaction.begin(animated: false)
        if isNew {
            chart.frame = CGRect(origin: .zero, size: size)
            layoutTotal(scale: scale)
        }
        layoutSections(scale: scale, force: isNew)
        LoomLayerTransaction.commit()
        updateTooltip(scale: scale, at: now)
    }

    var particlesFrozen = false {
        didSet {
            guard particlesFrozen != oldValue else { return }
            let frozen = particlesFrozen || PieChartLayer.reduceMotion()
            for section in sections.values {
                if let box = section.particleBox { SpoilerDust.freeze(box, frozen) }
            }
        }
    }

    final class Tooltip: CALayer {
        let material = LoomMaterial()
        let text = LoomActionlessDelegate.layer()
        var key: (LoomCoreTextBackend.Label, CGFloat, CGColor?, Bool)?

        override init() {
            super.init()
            delegate = LoomActionlessDelegate.shared
            cornerRadius = PieChartBubble.cornerRadius
            loomContinuousCorners = true
            masksToBounds = true
            text.anchorPoint = .zero
            addSublayer(material.root)
            addSublayer(text)
        }

        override init(layer: Any) { super.init(layer: layer) }
        required init?(coder: NSCoder) { nil }
    }

    private(set) var tooltip: Tooltip?
    private var leaving: Tooltip?

    private func updateTooltip(scale: CGFloat, at now: CFTimeInterval) {
        guard let bubble = state.bubble else { return hideTooltip(at: now) }
        let current: Tooltip
        if let t = tooltip {
            current = t
        } else {
            current = Tooltip()
            tooltip = current
            addSublayer(current)
            let opacity = bubble.opacity(at: now)
            if opacity < 1 { current.add(PieChartBubble.fade.animation(keyPath: "opacity", from: opacity, to: 1), forKey: "opacity") }
        }
        let tint = state.model.tooltipTint ?? CGColor(gray: 1, alpha: 0.8), dark = state.model.dark
        if let k = current.key, k.0 == bubble.badge, k.1 == scale, k.2 == tint, k.3 == dark {
        } else {
            let line = PieChartText.badgeLine(bubble.badge), metrics = PieChartBubble(label: line.labelSize)
            current.key = (bubble.badge, scale, tint, dark)
            current.text.contentsScale = scale
            current.text.bounds = CGRect(origin: .zero, size: line.labelSize)
            current.text.contents = PieChartText.image(line, size: line.labelSize, color: CGColor(gray: 0, alpha: 1), scale: scale, space: rasterSpace)
            if let material = LoomMaterialTemplates.material("window") {
                current.material.configure(key: LoomMaterialKey(material: material, dark: dark), tint: tint)
            }
            current.bounds.size = metrics.size
            current.text.position = metrics.textPosition
            current.material.layout(size: metrics.materialSize, radius: 0, curve: nil)
            if current.material.root.position != metrics.materialOrigin { current.material.root.position = metrics.materialOrigin }
        }
        if current.position != bubble.origin { current.position = bubble.origin }
    }

    private func hideTooltip(at now: CFTimeInterval) {
        guard let t = tooltip else { return }
        tooltip = nil
        leaving?.removeFromSuperlayer()
        leaving = t
        t.opacity = 0
        t.add(PieChartBubble.fade.animation(keyPath: "opacity", from: state.leaving?.opacity(at: now) ?? 0, to: 0), forKey: "opacity")
    }

    private func layoutSections(scale: CGFloat, force: Bool) {
        let model = state.model, layout = state.layout, chartFrame = layout.chartFrame
        let stroke = model.stroke ?? CGColor(gray: 1, alpha: 1)
        let labelColor = model.labelColor ?? CGColor(gray: 1, alpha: 1)
        for sector in state.sectors {
            let item = model.items[sector.index]
            let section: Section
            if let current = sections[item.id] {
                section = current
            } else {
                section = Section()
                sections[item.id] = section
                chart.addSublayer(section)
            }
            if section.frame != chartFrame { section.frame = chartFrame }
            let redraw = section.state.redraw(.init(sector: sector, inner: layout.innerRadius, strokeWidth: model.strokeWidth, color: item.color, stroke: stroke, scale: scale), force: force)
            if redraw == .nothing { continue }
            if redraw == .outline {
                section.update(color: item.color, size: chartFrame.size, path: CGPath.arcs(layout.ring(sector)), strokePath: CGPath.arcs([layout.wedge(sector)], from: layout.center),
                               strokeColor: stroke, strokeWidth: model.strokeWidth, scale: scale)
            }
            section.updateParticles(item.particle, imageScale: model.particleScale, frozen: particlesFrozen || PieChartLayer.reduceMotion())
            let (fontSize, labelCenter) = layout.label(sector.middle, sector.radius)
            section.updateLabel(layout.percentage(sector.count, total: state.total), fontSize: fontSize, color: labelColor, center: labelCenter, scale: scale, space: rasterSpace)
        }
        guard state.sectors.count != sections.count else { return }
        let shown = Set(state.sectors.map { model.items[$0.index].id })
        for (id, section) in sections where !shown.contains(id) {
            section.removeFromSuperlayer()
            sections[id] = nil
        }
    }

    private func layoutTotal(scale: CGFloat) {
        let model = state.model, color = model.textColor ?? CGColor(gray: 0, alpha: 1)
        let limit = state.layout.totalLimit
        let counter: CounterBox
        if !LoomPieChartLabelPlan.shouldRebuildTotal(currentText: totalKey?.0, currentLimit: totalKey?.1, nextText: model.text, nextLimit: limit, hasBox: totalBox != nil), let current = totalBox {
            counter = current
        } else {
            counter = PieChartText.counterBox(model.text, limit: limit)
            totalKey = (model.text, limit)
            totalBox = counter
        }
        let frame = state.layout.totalFrame(counter.size)
        if total.frame != frame { total.frame = frame }
        if total.contentsScale != scale { total.contentsScale = scale }
        if total.rasterSpace !== rasterSpace { total.rasterSpace = rasterSpace }
        total.show(counter, color: color, inset: Insets(), align: .start, reversed: false)
    }
}

private extension CGPath {
    static func arcs(_ arcs: [PieChartArc], from origin: CGPoint? = nil) -> CGPath {
        let path = CGMutablePath()
        if let origin { path.move(to: origin) }
        for arc in arcs { path.addArc(center: arc.center, radius: arc.radius, startAngle: arc.start, endAngle: arc.end, clockwise: arc.reversed) }
        path.closeSubpath()
        return path
    }
}

extension PieChartParticles {
    static func animate(_ layer: CALayer, _ track: Track, begin: CFTimeInterval) {
        guard let frames = PieChartParticleKeyframes(track) else { return }
        layer.position = frames.initial.position
        layer.opacity = frames.initial.alpha
        layer.transform = CATransform3DMakeScale(frames.initial.scale, frames.initial.scale, 1)
        let times = frames.discreteTimes.map { NSNumber(value: $0) }
        let path = CAKeyframeAnimation("position", values: frames.positions.map { NSValue(point: $0) }, times: frames.positionTimes.map { NSNumber(value: $0) })
        let alpha = CAKeyframeAnimation("opacity", values: frames.alphas.map { NSNumber(value: $0) }, times: times, mode: .discrete)
        let scale = CAKeyframeAnimation("transform", values: frames.scales.map { NSValue(caTransform3D: CATransform3DMakeScale($0, $0, 1)) }, times: times, mode: .discrete)
        for (key, a) in [("cycle", path), ("alpha", alpha), ("scale", scale)] as [(String, CAKeyframeAnimation)] {
            a.duration = frames.duration
            a.beginTime = begin
            a.repeatCount = .infinity
            layer.add(a, forKey: key)
        }
    }
}

enum PieChartText {
    struct Line {
        let box: TextBox
        let labelSize: CGSize
    }

    private static let baseFont = Style().font
    private static var fonts: [CGFloat: LoomFont] = [:]
    private static var digitWidths: [CGFloat: CGFloat] = [:]

    static func font(_ size: CGFloat) -> LoomFont {
        if let f = fonts[size] { return f }
        let f: LoomFont
        if let rounded = LoomFont.boldSystemFont(ofSize: size).loomRounded(size: size) {
            f = rounded
        } else {
            f = LoomFont.named(".SFCompactRounded-Semibold", size: size) ?? .systemFont(ofSize: size, weight: .heavy)
        }
        if fonts.count > PieChartSectionPlan.fontCacheLimit { fonts.removeAll() }
        fonts[size] = f
        return f
    }

    static func box(_ text: String, size: CGFloat, align: Align, width: CGFloat = .greatestFiniteMagnitude) -> TextBox {
        let font = font(size)
        let (lh, spacing) = LoomTypesetter.lineHeight(font)
        var line = LoomCoreTextBackend.line(text, font: font, fromContext: true)
        var w = LoomTypesetter.lineWidth(line)
        var truncated = false
        if w > width {
            let token = LoomCoreTextBackend.line("\u{2026}", font: font, fromContext: true)
            line = LoomCoreTextBackend.truncated(line, width: max(0, width), 0, token: token) ?? token
            w = min(width, LoomTypesetter.lineWidth(line))
            truncated = true
        }
        let x = LoomPieChartLabelPlan.alignedOriginX(lineWidth: w, centered: align == .center)
        var spec = baseFont
        spec.size = size
        let key = TextKey(text: text, font: spec, lineLimit: 1, align: align, strike: false, underline: false)
        let b = TextBox(key: key, width: width, lines: [line], origins: [CGPoint(x: x, y: LoomPieChartLabelPlan.baselineY(lineHeight: lh, spacing: spacing))], size: CGSize(width: ceil(w), height: lh))
        b.string = text as NSString
        b.lineHeight = lh
        b.truncated = truncated
        return b
    }

    static func badge(_ v: Value, theme: LoomTheme) -> LoomCoreTextBackend.Label? {
        if case .string = v { return .init(spans: .list([.record(["text": v])]), theme: theme) }
        return .init(spans: v, theme: theme)
    }

    static func badgeLine(_ string: LoomCoreTextBackend.Label) -> Line {
        let font = string.firstFont ?? LoomFont.systemFont(ofSize: 13)
        let (lh, spacing) = LoomTypesetter.lineHeight(font)
        let line = string.line, w = LoomTypesetter.lineWidth(line)
        var spec = baseFont
        spec.size = font.pointSize
        let key = TextKey(text: string.string, font: spec, lineLimit: 0, align: .start, strike: false, underline: false)
        let b = TextBox(key: key, width: .greatestFiniteMagnitude, lines: [line], origins: [CGPoint(x: 0, y: LoomPieChartLabelPlan.baselineY(lineHeight: lh, spacing: spacing))], size: CGSize(width: ceil(w), height: lh))
        b.string = string.string as NSString
        b.lineHeight = lh
        return Line(box: b, labelSize: CGSize(width: ceil(w), height: lh + spacing))
    }

    static func line(_ text: String, size: CGFloat) -> Line {
        let b = box(text, size: size, align: .start)
        let spacing = LoomTypesetter.lineHeight(font(size)).spacing
        return Line(box: b, labelSize: CGSize(width: b.size.width, height: ceil(b.size.height + spacing)))
    }

    static func digitWidth(_ size: CGFloat) -> CGFloat {
        if let w = digitWidths[size] { return w }
        let font = font(size)
        var width: CGFloat = 0
        for digit in 0...9 {
            let line = LoomCoreTextBackend.line("\(digit)", font: font)
            width = max(width, ceil(LoomTypesetter.lineWidth(line)))
        }
        if digitWidths.count > PieChartSectionPlan.fontCacheLimit { digitWidths.removeAll() }
        digitWidths[size] = width
        return width
    }

    static func measure(_ text: String, size: CGFloat, width: CGFloat) -> PieChartTotal<TextBox> {
        let (lh, spacing) = LoomTypesetter.lineHeight(font(size))
        return PieChartTotal(text, fontSize: size, width: width, digitWidth: digitWidth(size), height: lh + spacing) { character, remaining in
            let b = box(character, size: size, align: .center, width: remaining)
            return (b, b.size.width)
        }
    }

    static func counterBox(_ text: String, limit: CGFloat) -> CounterBox {
        let total = counter(text, limit: limit)
        let font = font(total.fontSize), baseline = total.cells.first?.glyph.origins.first?.y ?? 0
        var spec = baseFont
        spec.size = total.fontSize
        let key = CounterBox.Key(text: text, font: spec, count: text)
        return CounterBox(key: key, segments: total.segments, boxes: total.cells.map { $0.glyph }, offsets: total.cells.map { $0.x }, advances: total.cells.map { $0.advance }, size: total.size, baseline: baseline, mid: baseline - font.capHeight / 2, morphHeight: font.ascender - font.descender)
    }

    static func counter(_ text: String, limit: CGFloat) -> PieChartTotal<TextBox> {
        PieChartTotal.fitting(limit) { size, width in measure(text, size: size, width: width) }
    }

    private struct LabelKey: Hashable {
        let text: String
        let size: CGFloat
        let color: CGColor
        let scale: CGFloat
        let space: CGColorSpace
    }

    private static var labels: [LabelKey: (image: CGImage?, size: CGSize)] = [:]

    static func labelImage(_ text: String, size: CGFloat, color: CGColor, scale: CGFloat, space: CGColorSpace) -> (image: CGImage?, size: CGSize) {
        let key = LabelKey(text: text, size: size, color: color, scale: scale, space: space)
        if let hit = labels[key] { return hit }
        let l = line(text, size: size)
        let made = (image(l, size: l.labelSize, color: color, scale: scale, space: space), l.labelSize)
        if labels.count >= PieChartSectionPlan.labelCacheLimit { labels.removeAll(keepingCapacity: true) }
        labels[key] = made
        return made
    }

    static func image(_ line: Line, size: CGSize, color: CGColor, scale: CGFloat, space: CGColorSpace) -> CGImage? {
        render(size: size, scale: scale, space: space) { ctx in
            line.box.draw(in: ctx, color: color, height: line.box.size.height)
        }
    }

    private static func render(size: CGSize, scale: CGFloat, space: CGColorSpace, _ draw: (CGContext) -> Void) -> CGImage? {
        guard let pixels = LoomPieChartLabelPlan.pixelSize(pointSize: size, scale: scale, sideLimit: LoomRuntimeLimits.bitmapSide),
              let bitmap = LoomBitmap(width: pixels.width, height: pixels.height, space: space) else { return nil }
        let ctx = bitmap.context
        ctx.translateBy(x: 0, y: CGFloat(pixels.height))
        ctx.scaleBy(x: scale, y: -scale)
        draw(ctx)
        return bitmap.makeImage()
    }
}
