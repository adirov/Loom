import Foundation
import LoomCore
import LoomCoreAnimationCA
import LoomNavigation

extension LoomStepSliderMotion {
    static var reduceMotion: () -> Bool = { LoomMotionPreferences.reduceMotion }
}

final class StepSliderLayer: LoomLayer {
    let accentLine = LoomLensLayers.plain()
    let grayLine = LoomLensLayers.plain()
    let thumb = LoomLensLayers.plain()
    let lensHost = LoomLensLayers.plain()
    private(set) var lens: LoomLensLayers?
    private(set) var squares: [CALayer] = []
    private(set) var dots: [CALayer] = []
    private(set) var titleLayers: [CALayer] = []
    private(set) var imageLayers: [CALayer] = []
    private(set) var markerLayers: [CALayer] = []
    private(set) var geometry: LoomStepSliderGeometry?
    private(set) var pendingSelect: DispatchWorkItem?
    private var state = LoomStepSliderState()
    private var options: [LoomStepOption] = []
    private var titled = false
    private var ink = LoomStepSliderInk<CGColor>()
    private var insets = Insets()
    private var box: StepSliderBox?
    private var colors: LoomStepSliderPalette<CGColor>?
    private var images: ((String) -> CGImage?)?
    private var mirrored = false
    private var laidOutScale: CGFloat = 0
    private var textsMirrored = false
    var now: () -> CFTimeInterval = { CACurrentMediaTime() }
    var schedule: (TimeInterval, DispatchWorkItem) -> Void = { DispatchQueue.main.asyncAfter(deadline: .now() + $0, execute: $1) }
    var lensEnabled: () -> Bool = { LoomControlLens.enabled() && LoomLensLayers.available }

    override func commonInit() {
        super.commonInit()
        grayLine.anchorPoint = CGPoint(x: 1, y: 0)
        thumb.backgroundColor = LoomTheme.rgb(0xffffff)
        thumb.cornerRadius = LoomStepSliderGeometry.thumbSize.height / 2
        thumb.borderWidth = 0.5
        thumb.loomContinuousCorners = true
        thumb.zPosition = 1
        lensHost.zPosition = 2
        addSublayer(accentLine)
        addSublayer(grayLine)
        addSublayer(thumb)
        addSublayer(lensHost)
    }

    var current: Int { state.current }
    var tracking: Bool { state.tracking }
    var lifted: Bool { state.lifted }
    var dragPosition: CGFloat? { state.dragPosition }
    var stepRects: [CGRect] { geometry?.stepRects ?? [] }

    func accessibilityValue() -> String? {
        options.indices.contains(current) ? options[current].label : nil
    }

    override func configure(_ e: Element, theme: LoomTheme) {
        let nextOptions = LoomStepOption.read(e.style.steps)
        let nextTitled = e.style.stepsTitled
        let nextColors = LoomStepSliderPalette(e.style) { theme.color($0, default: $1) }
        let nextBox = e.textLayout as? StepSliderBox
        let nextMirrored = e.style.flipsForRightToLeft
        let changed = nextOptions != options || nextTitled != titled || insets != e.style.logicalPadding || box !== nextBox || colors != nextColors || nextMirrored != mirrored || contentsScale != laidOutScale
        mirrored = nextMirrored
        options = nextOptions
        titled = nextTitled
        insets = e.style.logicalPadding
        box = nextBox
        colors = nextColors
        images = theme.images
        if e.style.disabled {
            cancelTracking()
            cancelPendingSelection()
        }
        if state.show(e.style.value, count: options.count, changed: changed, at: now()) { layoutContent() }
    }

    override func layoutContent() {
        guard let colors else { return }
        let markerWidths = (box?.markers ?? []).map { $0.size.width }
        let g = LoomStepSliderGeometry(size: bounds.size, count: options.count, insets: insets, titled: titled, markerWidths: markerWidths, scale: contentsScale)
        geometry = g
        laidOutScale = contentsScale
        LoomLayerTransaction.still {
            lensHost.bounds = bounds
            lensHost.position = .zero
            lens?.layoutHost(lensHost.bounds)
            guard g.count > 0 else {
                for l in [accentLine, grayLine, thumb] { l.isHidden = true }
                sync(&squares, 0)
                sync(&dots, 0)
                sync(&titleLayers, 0)
                sync(&imageLayers, 0)
                sync(&markerLayers, 0)
                ink = LoomStepSliderInk()
                removeLens()
                return
            }
            for l in [accentLine, grayLine, thumb] { l.isHidden = false }
            accentLine.backgroundColor = colors.accent
            accentLine.frame = g.lineRect
            grayLine.backgroundColor = colors.gray
            grayLine.position = CGPoint(x: g.lineEnd, y: g.lineY)
            thumb.borderColor = colors.border
            sync(&squares, g.marks.count)
            sync(&dots, g.marks.count)
            for i in g.marks {
                squares[i].backgroundColor = colors.card
                squares[i].frame = g.squareRect(i)
                dots[i].frame = g.dotRect(i)
                dots[i].cornerRadius = LoomStepSliderGeometry.dot / 2
            }
            layoutTexts(g, colors: colors)
            counterMirrorTexts()
            showPosition()
        }
        if g.count > 0 { updateLens(from: nil, animation: .immediate) }
    }

    private func sync(_ layers: inout [CALayer], _ count: Int) {
        while layers.count > count { layers.removeLast().removeFromSuperlayer() }
        while layers.count < count {
            let l = LoomLensLayers.plain()
            l.contentsGravity = .center
            insertSublayer(l, below: thumb)
            layers.append(l)
        }
    }

    private func layoutTexts(_ g: LoomStepSliderGeometry, colors: LoomStepSliderPalette<CGColor>) {
        let markers = box?.markers ?? []
        let titles = box?.titles ?? []
        let labels = LoomStepSliderLabels(titles: titles.count, options: options)
        let shown = labels.titles == .none ? [] : titles
        sync(&markerLayers, markers.count)
        sync(&titleLayers, shown.count)
        sync(&imageLayers, labels.pictures.count)
        if ink.changes(texts: (markers + shown).map(\.serial), images: labels.images, colors: [colors.text, colors.secondary], scale: contentsScale) {
            for (i, b) in markers.enumerated() { paint(markerLayers[i], b, colors.text) }
            for (i, b) in shown.enumerated() { paint(titleLayers[i], b, colors.secondary) }
        }
        for (i, b) in markers.enumerated() { markerLayers[i].frame = g.markerRect(i, size: b.size) }
        let scale = max(1, contentsScale)
        let pictures = labels.pictures.map { images?($0) }
        let sizes = pictures.map { $0.map { CGSize(width: CGFloat($0.width) / scale, height: CGFloat($0.height) / scale) } }
        let placed = labels.frames(in: g, titles: shown.map(\.size), pictures: sizes)
        for (layer, frame) in zip(titleLayers, placed.titles) {
            layer.frame = frame
            layer.isHidden = frame.width == 0
        }
        for (i, layer) in imageLayers.enumerated() {
            layer.contents = pictures[i]
            layer.contentsScale = scale
            layer.frame = placed.pictures[i]
            layer.isHidden = placed.pictures[i].width == 0
        }
    }

    private func counterMirrorTexts() {
        guard mirrored || textsMirrored else { return }
        textsMirrored = mirrored
        let transform = mirrored ? CATransform3DMakeScale(-1, 1, 1) : CATransform3DIdentity
        for layer in markerLayers + titleLayers + imageLayers where !CATransform3DEqualToTransform(layer.transform, transform) {
            layer.transform = transform
        }
    }

    private func paint(_ layer: CALayer, _ box: TextBox, _ color: CGColor) {
        layer.contentsScale = contentsScale
        layer.contents = TextRasterizer.draw(box, color: color, size: box.size, scale: contentsScale, inset: Insets(), align: .start, space: rasterSpace)
    }

    private func showPosition() {
        guard let g = geometry, g.count > 0, let colors else { return }
        let position = state.target
        func color(_ passed: Bool) -> CGColor { passed ? colors.accent : colors.gray }
        thumb.frame = g.thumbRect(at: position)
        grayLine.bounds = CGRect(x: 0, y: 0, width: g.remainder(after: position), height: 2)
        for (i, dot) in dots.enumerated() { dot.backgroundColor = color(LoomStepSliderGeometry.isPassed(i, at: position)) }
        guard let settle = state.settle(at: now()) else {
            for l in [thumb, grayLine] + dots { l.removeAnimation(forKey: "stepSettle") }
            return
        }
        let begin = convertTime(settle.begin, from: nil)
        func play(_ a: CAAnimation, on layer: CALayer) {
            a.duration = LoomStepSliderMotion.settle.duration
            a.beginTime = begin
            a.fillMode = .backwards
            layer.add(a, forKey: "stepSettle")
        }
        let move = CAKeyframeAnimation(keyPath: "position.x")
        move.values = settle.positions.map(g.centerX)
        move.calculationMode = .linear
        play(move, on: thumb)
        play(LoomStepSliderMotion.settle.animation(keyPath: "bounds.size.width", from: g.remainder(after: settle.from), to: grayLine.bounds.width), on: grayLine)
        for (i, dot) in dots.enumerated() {
            guard let track = settle.dotTrack(i) else {
                dot.removeAnimation(forKey: "stepSettle")
                continue
            }
            let a = CAKeyframeAnimation("backgroundColor", values: track.passed.map(color), times: track.times.map { NSNumber(value: $0) }, mode: .discrete)
            play(a, on: dot)
        }
    }

    private func removeLens() {
        LoomLensLayers.unmount(&lens)
        restoreThumb()
    }

    private func updateLens(from previous: CGRect?, animation: LoomLensAnimation, reduceMotion: Bool? = nil, enabled: Bool? = nil) {
        let reduced = reduceMotion ?? ((lifted || lens != nil) && LoomStepSliderMotion.reduceMotion())
        let motion = state.lens(installed: lens != nil, reduceMotion: reduced, enabled: enabled ?? lensEnabled())
        guard motion != .unchanged else { return }
        guard motion != .remove, let g = geometry else {
            removeLens()
            return
        }
        let pose = state.lensPose(in: g, from: previous)
        let opacity = LoomLensLayers.updateThumb(&lens, in: lensHost, pose: pose, creates: pose.isLifted, scale: contentsScale, animation: animation)
        if lens == nil {
            restoreThumb()
        } else {
            fadeThumb(to: opacity)
        }
    }

    private func restoreThumb() {
        thumb.removeAnimation(forKey: "stepFade")
        thumb.opacity = 1
    }

    private func fadeThumb(to opacity: Float) {
        guard thumb.opacity != opacity else { return }
        let previous = thumb.presentation()?.opacity ?? thumb.opacity
        LoomLayerTransaction.still {
            thumb.opacity = opacity
            thumb.add(LoomStepSliderMotion.fade.animation(keyPath: "opacity", from: previous, to: opacity), forKey: "stepFade")
        }
    }

    private func cancelPendingSelection() {
        pendingSelect?.cancel()
        pendingSelect = nil
        state.dropCommit()
    }

    @discardableResult
    func press(at p: CGPoint) -> Bool {
        guard let g = geometry else { return false }
        let reduceMotion = LoomStepSliderMotion.reduceMotion()
        let enabled = !reduceMotion && lensEnabled()
        guard let from = state.press(at: p, in: g, lifts: enabled, reduceMotion: reduceMotion, time: now()) else { return false }
        cancelPendingSelection()
        LoomLayerTransaction.still { showPosition() }
        updateLens(from: g.thumbRect(at: from), animation: .spring(duration: LoomStepSliderMotion.lensDuration), reduceMotion: reduceMotion, enabled: enabled)
        return true
    }

    func drag(to p: CGPoint) {
        guard let g = geometry, state.drag(toX: p.x, in: g) else { return }
        LoomLayerTransaction.still { showPosition() }
        updateLens(from: nil, animation: .immediate)
    }

    func release(commit: @escaping (Int) -> Void) {
        let reduceMotion = LoomStepSliderMotion.reduceMotion()
        guard let release = state.release(reduceMotion: reduceMotion, time: now()) else { return }
        LoomLayerTransaction.still { showPosition() }
        updateLens(from: geometry?.thumbRect(at: release.from), animation: .spring(duration: LoomStepSliderMotion.lensDuration), reduceMotion: reduceMotion)
        guard release.changes else { return }
        let work = DispatchWorkItem { [weak self] in
            self?.pendingSelect = nil
            self?.state.report(release.index)
            commit(release.index)
        }
        pendingSelect = work
        schedule(LoomStepSliderMotion.applyDelay, work)
    }

    func cancelTracking() {
        guard state.cancelPress() else { return }
        LoomLayerTransaction.still { showPosition() }
        lens?.reset()
        restoreThumb()
    }

    func reset() {
        cancelPendingSelection()
        state = LoomStepSliderState()
        ink = LoomStepSliderInk()
        box = nil
        colors = nil
        geometry = nil
        options = []
        removeLens()
        for l in [thumb, grayLine] + dots { l.removeAnimation(forKey: "stepSettle") }
    }
}
