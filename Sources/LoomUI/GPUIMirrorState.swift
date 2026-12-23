#if (DEBUG || LOOM_BENCH) && os(macOS)
import LoomCore

struct GPUILayerDrawing {
    let value: GPUIDrawing
    let size: CGSize
    let gravity: LoomGravity

    init?(_ layers: GPUIMirrorLayers) {
        let layer = layers.model, shown = layers.shown
        let kind = type(of: layer), drawing: GPUIDrawing?
        if kind == TextLayer.self || kind == FlatLayer.self { drawing = (layer as? LoomLayer)?.gpuiDrawing }
        else { return nil }
        guard let value = drawing else { return nil }
        self.value = value
        size = value.natural(contentsScale: shown.contentsScale)
        gravity = LoomGravity(shown.contentsGravity)
    }
}

struct GPUILayerSpill {
    let bounds: CGRect
    let area: CGRect?
}

struct GPUILayerShadow {
    var color: UInt32
    var offset: CGSize
    var radius: CGFloat
    var path: CGPath?
    var outline: GPUIRoundedBox?
}

final class GPUIColors {
    private var known: [ObjectIdentifier: (CGColor, UInt32)] = [:]

    func trim() {
        if GPUIMirrorStatePolicy.shouldTrimColors(count: known.count) { known.removeAll(keepingCapacity: true) }
    }

    func color(_ color: CGColor?) -> UInt32 {
        guard let color else { return 0 }
        let key = ObjectIdentifier(color)
        if let found = known[key] { return found.1 }
        let packed = GPUIColor.packed(color)
        known[key] = (color, packed)
        return packed
    }
}

final class GPUILayerStyle {
    var corners: GPUILayerCorners
    var background: UInt32 = 0
    var borderWidth: CGFloat = 0
    var border: UInt32 = 0
    var shadow: GPUILayerShadow?
    private let shown: CALayer
    private(set) lazy var roundedBox = (shown as? CAShapeLayer)?.path.flatMap { GPUIRoundedBox($0) }

    init(_ layers: GPUIMirrorLayers, casts: Bool, colors: GPUIColors) {
        shown = layers.shown
        corners = GPUILayerCorners(shown, radius: shown.cornerRadius)
        background = colors.color(shown.backgroundColor)
        borderWidth = shown.borderWidth
        if borderWidth > 0 { border = colors.color(shown.borderColor) }
        if casts {
            let path = shown.shadowPath
            shadow = GPUILayerShadow(color: colors.color(shown.shadowColor), offset: shown.shadowOffset, radius: shown.shadowRadius,
                                     path: path, outline: path.flatMap { GPUIRoundedBox($0) })
        }
    }
}

final class GPUILayerState {
    private struct Clock {
        var epoch: Int
        var host: Double
        var local: Double
        var rate: Double
    }

    private(set) var layers: GPUIMirrorLayers
    var parent: GPUILayerState?
    var index = 0
    var children: [GPUILayerState] = []
    var mask: GPUILayerState?
    private(set) var stale = GPUILayerParts.whole
    var needsChildren = true
    var needsMask = true
    var isDirty = true
    var isRoot = false
    var checksBlend = true
    var checksOrder = true
    var emitted: GPUIEmission?
    var emittedOpacity: Float = 1
    var pushesTransform = false
    var shownImage: GPUIResource?
    var pendingImage: GPUIResource?
    var preparedImage: GPUIResource?

    private(set) var kind = GPUIMirrorKind.plain
    private(set) var isGlassContainer = false
    private(set) var isHostedGlass = false
    private(set) var isHidden = false
    private(set) var isAnimated = false
    private(set) var opacity: Float = 1
    private(set) var geometry: GPUILayerGeometry
    private(set) var masksToBounds = false
    private(set) var contents: GPUILayerContents?
    private(set) var drawing: GPUILayerDrawing?
    private(set) var shadowOpacity: Float = 0
    private let colors: GPUIColors
    private var readStyle: GPUILayerStyle?
    private var readFilter = false
    private var knownFilter: String?
    private var tracks: GPUILayerTracks?
    private var model: GPUIAnimated?
    private var clock: Clock?
    private(set) var animatesTransform = false
    private(set) var isRedrawn = true
    private var isUnusual = false
    private var look: GPUIAnimatedLook?
    private var picture: AnyObject?
    private(set) var outline: GPUIOutline?
    private(set) var rest = GPUILayerGeometry()
    private var knownReach: LoomMotionReach?
    var knownArea: CGRect??
    var spill: GPUILayerSpill?

    var corners: GPUILayerCorners { style.corners }
    var cornerRadius: CGFloat { corners.radius }
    var isContinuous: Bool { corners.isContinuous }
    var background: UInt32 { style.background }
    var borderWidth: CGFloat { style.borderWidth }
    var border: UInt32 { style.border }
    var isStale: Bool { !stale.isEmpty }
    var shadow: GPUILayerShadow? { shadowOpacity > 0 ? style.shadow : nil }
    var roundedBox: GPUIRoundedBox? { outline.map { GPUIRoundedBox($0) } ?? style.roundedBox }

    var filter: String? {
        if readFilter { return knownFilter }
        readFilter = true
        knownFilter = layers.filterName
        return knownFilter
    }

    var blend: GPUIBlend? {
        GPUIMirrorStatePolicy.blend(for: filter, softLight: .softLight, imageSoftLight: .imageSoftLight)
    }

    var reach: LoomMotionReach {
        if let knownReach { return knownReach }
        let reach = tracks?.reach ?? layers.motionReach
        knownReach = reach
        return reach
    }

    private var style: GPUILayerStyle {
        if let readStyle { return readStyle }
        let style = GPUILayerStyle(layers, casts: shadowOpacity > 0, colors: colors)
        readStyle = style
        return style
    }

    init(layers: GPUIMirrorLayers, colors: GPUIColors) {
        self.layers = layers
        self.colors = colors
        geometry = GPUILayerGeometry()
    }

    func read(in mirror: GPUIMirror, delay: Double = 0) {
        if isStale || delay != 0 { isRedrawn = true }
        if delay == 0, isStale ? refresh(in: mirror) : advance(in: mirror) { return }
        isRedrawn = true
        tracks = nil
        model = nil
        look = nil
        picture = nil
        outline = nil
        animatesTransform = false
        if isStale { isUnusual = false }
        readTree()
        if stale.contains(.look) { parent?.checksBlend = true }
        let redraws = stale.contains(.contents)
        stale = []
        readStyle = nil
        readFilter = false
        isHidden = GPUIMirrorStatePolicy.isHidden(layerHidden: layer.isHidden, isRoot: isRoot)
        spill = nil
        guard !isHidden else {
            isAnimated = false
            return
        }
        let classified = mirror.classify(layer)
        kind = GPUIMirrorStatePolicy.kind(classified.kind, parent: parent?.kind, isSystemMaterial: mirror.isSystemMaterial(layer))
        isGlassContainer = classified.isGlassContainer
        isHostedGlass = layer is LoomGlassHostLayer
        isAnimated = !(layer.animationKeys()?.isEmpty ?? true)
        if isAnimated { rest = GPUILayerGeometry(layer, isTransformLayer: kind == .transform) }
        if isAnimated, !isUnusual, delay == 0, GPUIMirrorStatePolicy.canRetrack(kind: kind), !isHostedGlass {
            tracks = GPUILayerTracks(layer, model: rest)
            if tracks != nil {
                model = GPUIAnimated(rest, opacity: layer.opacity, cornerRadius: layer.cornerRadius)
            } else {
                isUnusual = !GPUILayerTracks.isPending(layer)
            }
        }
        layers.shown = isAnimated && tracks == nil ? mirror.presented(layer, delay: delay) : layer
        opacity = shown.opacity
        let depth = geometry.zPosition
        geometry = GPUILayerGeometry(shown, isTransformLayer: kind == .transform)
        if geometry.zPosition != depth { parent?.checksOrder = true }
        masksToBounds = shown.masksToBounds
        let old = contents
        contents = kind == .native ? nil : GPUILayerContents(shown, model: layer)
        drawing = GPUILayerDrawing(layers)
        if !redraws, let old, let contents, old.value === contents.value {
            contents.isPrepared = old.isPrepared
            contents.isRastered = old.isRastered
        }
        shadowOpacity = shown.shadowOpacity
        guard tracks != nil else { return }
        geometry.anchorZ = layer.anchorPointZ
        geometry.isDoubleSided = layer.isDoubleSided
        _ = animate(in: mirror)
    }

    private func readTree() {
        knownReach = nil
        knownArea = nil
        guard stale.contains(.tree) else { return }
        needsChildren = true
        needsMask = true
        spill = nil
    }

    private func refresh(in mirror: GPUIMirror) -> Bool {
        guard stale != .whole, !isHidden, !isHostedGlass, shown === layer, !isAnimated || tracks != nil, !stale.contains(.tree) || parent?.kind != .material, !layer.isHidden || isRoot else { return false }
        if stale.contains(.motion) || tracks?.changesLook == true && !stale.isDisjoint(with: [.look, .contents]) {
            guard retrack(in: mirror) else { return false }
        } else if !stale.isDisjoint(with: [.place, .look]), stale.contains(.place) || tracks != nil {
            let own = GPUILayerGeometry(layer, isTransformLayer: kind == .transform)
            if tracks != nil {
                guard own.transformIsIdentity, rest.transformIsIdentity else { return false }
                follow(own)
            } else {
                geometry = own
            }
            spill = nil
        }
        if stale.contains(.look) {
            opacity = layer.opacity
            masksToBounds = layer.masksToBounds
            shadowOpacity = layer.shadowOpacity
            readStyle = nil
            readFilter = false
            spill = nil
        }
        if stale.contains(.contents), kind != .native {
            contents = GPUILayerContents(layer, model: layer)
            drawing = GPUILayerDrawing(layers)
            spill = nil
        }
        if tracks != nil, !animate(in: mirror) { return false }
        readTree()
        stale = []
        return true
    }

    private func follow(_ own: GPUILayerGeometry) {
        model = GPUIAnimated(own, opacity: layer.opacity, cornerRadius: layer.cornerRadius)
        rest = own
        animatesTransform = false
        geometry = own
        geometry.anchorZ = layer.anchorPointZ
        geometry.isDoubleSided = layer.isDoubleSided
    }

    private func advance(in mirror: GPUIMirror) -> Bool {
        if animate(in: mirror) { return true }
        guard tracks != nil, shown === layer, retrack(in: mirror) else { return false }
        readTree()
        return tracks == nil || animate(in: mirror)
    }

    private func retrack(in mirror: GPUIMirror) -> Bool {
        guard GPUIMirrorStatePolicy.canRetrack(kind: kind) else { return false }
        forgetLook()
        let animates = !(layer.animationKeys()?.isEmpty ?? true)
        let own = GPUILayerGeometry(layer, isTransformLayer: false)
        if own.zPosition != geometry.zPosition { parent?.checksOrder = true }
        if animates {
            guard let found = GPUILayerTracks(layer, model: own) else { return false }
            tracks = found
            follow(own)
        } else {
            tracks = nil
            model = nil
            animatesTransform = false
            geometry = own
            opacity = layer.opacity
        }
        isAnimated = animates
        isRedrawn = true
        if let readStyle, readStyle.corners.radius != layer.cornerRadius { self.readStyle = nil }
        return true
    }

    private func forgetLook() {
        guard let last = look else { return }
        look = nil
        outline = nil
        readStyle = nil
        if last.shadowOpacity != nil { shadowOpacity = layer.shadowOpacity }
        show(nil)
    }

    private func show(_ next: AnyObject?) {
        guard next !== picture else { return }
        picture = next
        contents = GPUILayerContents(layer, model: layer, showing: next)
        spill = nil
        knownArea = nil
    }

    private func animateLook(by tracks: GPUILayerTracks, at now: Double) -> Bool {
        var next = GPUIAnimatedLook()
        guard tracks.apply(at: now, to: &next) else { return false }
        let last = look ?? GPUIAnimatedLook()
        guard next != last else { return true }
        look = next
        isRedrawn = true
        if next.shadowOpacity != last.shadowOpacity { shadowOpacity = next.shadowOpacity.map { Float($0) } ?? layer.shadowOpacity }
        if next.background == nil, last.background != nil { readStyle = nil }
        if next.shadowBox == nil, last.shadowBox != nil { readStyle = nil }
        if shadowOpacity > 0, readStyle?.shadow == nil { readStyle = nil }
        let style = style
        if let shown = next.background { style.background = GPUIColor.pack([shown.x, shown.y, shown.z, shown.w]) }
        if let box = next.shadowBox, let corner = next.shadowCorner { style.shadow?.outline = GPUIRoundedBox(sides: box, radii: corner) }
        if next.picture != last.picture { show(tracks.picture(next)) }
        if next.outline != last.outline { outline = tracks.outline(next) }
        return true
    }

    private func time(in mirror: GPUIMirror) -> Double {
        if let clock, clock.epoch == mirror.timing { return GPUIMirrorStatePolicy.clockValue(local: clock.local, host: clock.host, rate: clock.rate, now: mirror.now) }
        let sample = GPUIMirrorStatePolicy.sampleClock(now: mirror.now) { layer.convertTime($0, from: nil) }
        clock = Clock(epoch: mirror.timing, host: mirror.now, local: sample.value, rate: sample.rate)
        return sample.value
    }

    private func animate(in mirror: GPUIMirror) -> Bool {
        guard let tracks, var sample = model else { return false }
        let now = time(in: mirror)
        guard tracks.apply(at: now, to: &sample), !tracks.changesLook || animateLook(by: tracks, at: now) else { return false }
        mirror.keepAnimating()
        let changes = GPUIMirrorStatePolicy.animationChanges(
            boundsChanged: geometry.bounds != sample.bounds, cornerRadiusChanged: sample.cornerRadius != Double(cornerRadius),
            movesTransform: sample.movesTransform, animatesTransform: animatesTransform)
        if changes.redrawn { isRedrawn = true }
        if changes.clearSpill { spill = nil }
        geometry.position = sample.position
        geometry.bounds = sample.bounds
        if sample.movesTransform || animatesTransform {
            geometry.transform = sample.matrix
        }
        animatesTransform = sample.movesTransform
        opacity = Float(sample.opacity)
        if sample.cornerRadius != Double(cornerRadius) {
            readStyle?.corners = GPUILayerCorners(layer, radius: CGFloat(sample.cornerRadius))
        }
        return true
    }

    func matches(_ other: GPUILayerState) -> Bool {
        guard isHidden == other.isHidden else { return false }
        guard !isHidden else { return true }
        return kind == other.kind && isAnimated == other.isAnimated && opacity == other.opacity && geometry.bounds == other.geometry.bounds
            && geometry.position == other.geometry.position && geometry.anchor == other.geometry.anchor && geometry.zPosition == other.geometry.zPosition
            && geometry.isFlipped == other.geometry.isFlipped && geometry.transform == other.geometry.transform
            && geometry.sublayerTransform == other.geometry.sublayerTransform
            && masksToBounds == other.masksToBounds && cornerRadius == other.cornerRadius && maskedCorners == other.maskedCorners && isContinuous == other.isContinuous
            && background == other.background && borderWidth == other.borderWidth && border == other.border
            && contents?.value === other.contents?.value && drawing?.value === other.drawing?.value
            && contents?.rect == other.contents?.rect && contents?.center == other.contents?.center
            && contents?.gravity == other.contents?.gravity && contents?.scale == other.contents?.scale
            && shadowOpacity == other.shadowOpacity && shadow?.color == other.shadow?.color && shadow?.offset == other.shadow?.offset
            && shadow?.radius == other.shadow?.radius && shadow?.path === other.shadow?.path && filter == other.filter
    }

    var hasCurrentTree: Bool {
        if !needsMask, mask?.layer !== layer.mask { return false }
        guard !needsChildren else { return true }
        let sublayers = layer.sublayers ?? []
        return sublayers.count == children.count && zip(sublayers, children).allSatisfy { $0 === $1.layer }
    }

    func takeRedraw() -> Bool {
        defer { isRedrawn = false }
        return isRedrawn
    }

    func detach() {
        parent = nil
        children = []
        mask = nil
        emitted = nil
        spill = nil
    }

    func expire(_ parts: GPUILayerParts = .whole) {
        stale.formUnion(parts)
        if parts.contains(.look) { parent?.checksBlend = true }
        if parts.contains(.place) { parent?.checksOrder = true }
        if !parts.isDisjoint(with: [.place, .look, .contents, .tree, .motion, .whole]) { spill = nil }
        markDirty()
    }

    private func markDirty() {
        var state: GPUILayerState? = self
        while let current = state, !current.isDirty {
            current.isDirty = true
            state = current.parent
        }
    }
}
#endif
