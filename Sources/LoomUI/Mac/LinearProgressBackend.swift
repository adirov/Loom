import LoomCore
import LoomCoreAnimationCA

final class LoomLinearBar {
    static let widthKey = "trackWidth" as NSString as String
    static let positionKey = "position" as NSString as String

    let container = LoomLinearBar.plain()
    private let fetchingLayer = LoomLinearBar.track()
    private let previewLayer = LoomLinearBar.track()
    private let progressLayer = LoomLinearBar.track()
    private var rangeLayers: [LoomLinearLayer] = []
    private let scrubber = LoomLinearBar.plain()
    private var picture = LoomLinearPicture()
    private var geometry = LoomLinearGeometry()
    private var optionsSource: Value = .null
    private var progress: CGFloat = 0
    private var laid: LoomLinearParts?
    var scrubbing: CGFloat?
    var now: () -> Double = { LoomLinearLayer.time() }

    private var run = LoomLinearPlayback()

    static func plain() -> LoomLinearLayer { .plain(delegate: LoomActionlessDelegate.shared) }
    static func track() -> LoomLinearLayer { .track(delegate: LoomActionlessDelegate.shared) }

    init() {
        container.masksToBounds = true
        container.loomContinuousCorners = true
        container.addSublayer(fetchingLayer)
        previewLayer.isHidden = true
        container.addSublayer(previewLayer)
        container.addSublayer(progressLayer)
    }

    var current: CGFloat { scrubbing ?? progress }

    func attach(to host: LoomLayer) {
        guard container.superlayer !== host else { return }
        host.addSublayer(container)
        host.addSublayer(scrubber)
    }

    func fraction(atX x: CGFloat, bounds: CGRect, scale: CGFloat) -> CGFloat {
        geometry.fraction(atX: x, bounds: bounds, scale: scale)
    }

    private var paint: LoomLinearPaint?
    private var fetchingColor: CGColor?
    private var state = LoomLinearLayout()

    func motion(playback v: Value, fraction: CGFloat, lineWidth: CGFloat, bounds: CGRect, scale: CGFloat, curve: LoomCurve?) {
        state.play(LoomLinearOptions.playback(v))
        geometry.height = lineWidth
        progress = fraction.isNaN ? 1 : fraction
        layout(bounds: bounds, scale: scale, curve: curve)
    }

    func configure(_ s: Style, theme: LoomTheme, fraction: CGFloat, lineWidth: CGFloat, bounds: CGRect, scale: CGFloat, curve: LoomCurve?, images: ((String) -> CGImage?)?) {
        if s.linear != optionsSource {
            geometry.options = LoomLinearOptions(s.linear)
            optionsSource = s.linear
            state.invalidate()
        }
        state.play(LoomLinearOptions.playback(s.playback))
        geometry.height = lineWidth
        if geometry.insets != s.padding { geometry.insets = s.padding }
        progress = fraction.isNaN ? 1 : fraction
        let next = LoomLinearPaint(tint: s.tint, background: s.background, fetching: geometry.options.fetchingColor, preview: geometry.options.previewColor)
        if paint != next {
            paint = next
            let fetching = theme.color(ColorRef(next.fetching), default: "disabledTrack")
            fetchingColor = fetching
            progressLayer.backgroundColor = theme.color(next.tint, default: "accent")
            container.backgroundColor = theme.colorOrNil(next.background)
            for l in [fetchingLayer] + rangeLayers { l.backgroundColor = fetching }
            previewLayer.backgroundColor = theme.colorOrNil(ColorRef(next.preview))
        }
        if picture.needsUpdate(to: geometry.options.scrubber, scale: scale, shownScale: scrubber.contentsScale) {
            state.invalidate()
            let image = picture.load(images)
            scrubber.isHidden = image == nil
            if let image { scrubber.show(image, scale: scale) } else { scrubber.contents = nil }
        }
        layout(bounds: bounds, scale: scale, curve: curve)
    }

    func layout(bounds: CGRect, scale: CGFloat, curve: LoomCurve? = nil) {
        let value = current, curve = state.playback == nil && scrubbing == nil ? curve : nil
        switch state.step(to: value, geometry: geometry, bounds: bounds, scale: scale, scrubbing: scrubbing != nil, animated: curve != nil) {
        case .keep: return
        case .follow:
            if let playback = state.playback, let laid { applyPlayback(playback, laid) }
            return
        case .place: break
        }
        let shown = curve == nil ? nil : shown()
        let parts = geometry.parts(at: value, in: bounds, scale: scale, scrubber: picture.isShown ? scrubber.bounds.size : nil)
        if parts.container.width != laid?.container.width { run.reposition() }
        container.place(parts.container)
        container.round(geometry.radius)
        fetchingLayer.place(parts.fetching)
        fetchingLayer.round(geometry.radius)
        while rangeLayers.count > parts.ranges.count { rangeLayers.removeLast().removeFromSuperlayer() }
        while rangeLayers.count < parts.ranges.count {
            let l = LoomLinearBar.track()
            l.backgroundColor = fetchingColor
            container.insertSublayer(l, below: previewLayer)
            rangeLayers.append(l)
        }
        for (l, frame) in zip(rangeLayers, parts.ranges) {
            l.place(frame)
            l.round(geometry.radius)
        }
        if let preview = parts.preview { previewLayer.place(preview) }
        if previewLayer.isHidden != (parts.preview == nil) { previewLayer.isHidden = parts.preview == nil }
        progressLayer.round(geometry.progressRadius)
        if let playback = state.playback, scrubbing == nil {
            let end = parts.played(1)
            place(end)
            applyPlayback(playback, end)
            return
        }
        if run.source != nil {
            run = LoomLinearPlayback()
            stop()
        }
        place(parts)
        guard let curve else { return stop() }
        guard let glide = LoomLinearGlide(from: shown, to: parts, curve: curve, at: now()) else { return }
        if let curve = glide.width {
            progressLayer.add(curve.animation(keyPath: "bounds.size.width", from: glide.from.progress.width, to: parts.progress.width), forKey: LoomLinearBar.widthKey)
        }
        if let curve = glide.scrubber, let from = glide.from.scrubber, let to = parts.scrubber {
            scrubber.add(curve.animation(keyPath: "position", from: NSValue(point: from.origin), to: NSValue(point: to.origin)), forKey: LoomLinearBar.positionKey)
        }
    }

    private func place(_ parts: LoomLinearParts) {
        laid = parts
        progressLayer.place(parts.progress)
        if let frame = parts.scrubber { scrubber.place(frame) }
    }

    private func stop() {
        progressLayer.removeAnimation(forKey: LoomLinearBar.widthKey)
        scrubber.removeAnimation(forKey: LoomLinearBar.positionKey)
    }

    private func shown() -> LoomLinearParts? {
        var parts = laid
        if progressLayer.animation(forKey: LoomLinearBar.widthKey) != nil, let width = progressLayer.presentation()?.bounds.width { parts?.progress.size.width = width }
        if scrubber.animation(forKey: LoomLinearBar.positionKey) != nil, let origin = scrubber.presentation()?.position { parts?.scrubber?.origin = origin }
        return parts
    }

    private func applyPlayback(_ p: LoomLinearOptions.Playback, _ parts: LoomLinearParts) {
        let t = now()
        let attached = run.isRunning(at: t) && progressLayer.animation(forKey: LoomLinearBar.widthKey) != nil
            && (parts.scrubber == nil || scrubber.animation(forKey: LoomLinearBar.positionKey) != nil)
        switch run.apply(p, at: t, width: parts.container.width, scrubber: parts.scrubber ?? .zero, attached: attached) {
        case .keep: return
        case .finish: stop()
        case let .start(p):
            let from = parts.played(0), to = parts.played(1)
            play(p, on: progressLayer, "bounds.size.width", from: from.progress.width, to: to.progress.width, key: LoomLinearBar.widthKey)
            if let a = from.scrubber, let b = to.scrubber {
                play(p, on: scrubber, "position", from: NSValue(point: a.origin), to: NSValue(point: b.origin), key: LoomLinearBar.positionKey)
            }
        }
    }

    func revive() {
        guard run.isPlaying, let source = run.source, let laid else { return }
        applyPlayback(source, laid)
    }

    private func play(_ p: LoomLinearOptions.Playback, on layer: LoomLinearLayer, _ keyPath: String, from: Any, to: Any, key: String) {
        layer.play(keyPath, from: from, to: to, duration: p.duration, begin: p.begin, offset: p.offset, speed: p.speed, key: key)
    }

    var isPlaying: Bool { run.isPlaying }
    var live: Bool { geometry.options.live }

    func scrub(_ f: CGFloat?, bounds: CGRect, scale: CGFloat) {
        scrubbing = f
        state.invalidate()
        run = LoomLinearPlayback()
        layout(bounds: bounds, scale: scale)
    }
}
