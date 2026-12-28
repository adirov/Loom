import Foundation
import LoomCore
import LoomCoreAnimation
import LoomCoreAnimationCA

class LoomPageLayers: LoomHostedMediaHost, LoomSurfaceHost, LoomTextLayerHost, LoomImageLayerHost, LoomShaderHost, LoomGlassHost {
    weak var hostView: LoomHost?, mediaVisibilityView: LoomHost?
    var mediaOwnerView: LoomHost? { mediaVisibilityView ?? hostView }
    var theme: LoomTheme { didSet { themeGeneration &+= 1; suppliedWallpaper = nil } }
    var isPiece = false
    weak var pieceDriver: LoomFrameDriver?
    var frameDriver: LoomFrameDriver? { pieceDriver ?? hostView as? LoomFrameDriver }
    private(set) lazy var screenWallpapers = NSHashTable<Element>.weakObjects()
    var materialTint: (value: Value, generation: Int, color: CGColor)?
    private(set) var themeGeneration = 0
    let boundLayers = LoomThemeBindings<LoomLayer>()
    var themeBindings: [LoomLayer?] { boundLayers.slots }
    var readsThemeWallpaper = false
    var suppliedWallpaper: (mode: LoomWallpaperMode?, phase: Int)?
    var detaches = 0, renders = 0, placements = 0
    var imagesReleased = false
    let root: CALayer
    var scale: CGFloat = 2, interfaceScale: CGFloat = 1
    var fractionalLayerFrameIDs: Set<String> = []
    var fractionalFrames = false
    var segmentsCount = 0, colorPickersCount = 0, timePickersCount = 0, codeFieldsCount = 0, keyEntriesCount = 0
    var hasVerticalSlider = false
    var space = LoomRasterSpace.of(nil)
    var createMargin: CGFloat = 200, keepMargin: CGFloat = 520
    var liveLayers = 0, createdLayers = 0
    var hostedPlaybackChecks = 0, hostedPlaybackSkips = 0
    var counters = LoomRenderCounters()
    func didDrawLiveText() { counters.liveTextDrawn &+= 1 }
    static var skipsStableHostedPlayback = true
    var cubeSettles: [ObjectIdentifier: CGFloat] = [:]
    private(set) lazy var revivableLayers = NSHashTable<CALayer>.weakObjects()
    let gradientSpaces = LoomGradientSpaces<CAGradientLayer>()

    func reviveAnimations() {
        for layer in revivableLayers.allObjects {
            (layer as? InfiniteProgressLayer)?.revive()
            (layer as? BarLayer)?.linear?.revive()
            (layer as? RadialProgressLayer)?.reviveRotation()
        }
    }
    var windowInactive = false
    var animation: Double = 0
    var flushCurve: LoomCurve?
    var rescaling = false, tracking = false, liveResizing = false
    private weak var cachedScrollLayer: ScrollLayer?
    private var cachedScrollWindow: CGRect = .zero
    var suppressesLayoutAnimations: Bool { liveResizing || rescaling || LoomView.isReplacingAppearance }
    var trust: LoomTrust = .untrusted
    var effectBudget: LoomEffectBudget?
    var emitterGate = LoomUserActionGate(runsPerAction: LoomEffectBudget.plugin.emitters)
    var shaderLibrary: Int?, portableShaders: Set<String> = []
    var hostedLayers: LoomHostedLayerFactory?, hostedLayerFilter: LoomHostedLayerFilter?
    var followsMedia = false
    func offersHostedLayer(_ e: Element) -> Bool {
        hostedLayers != nil && (hostedLayerFilter?(e) ?? true)
    }
    weak var lifted: Element? {
        didSet {
            guard lifted !== oldValue else { return }
            if let oldValue { observeBlendingGlassChange(oldValue, structureChanged: true) }
            if let lifted { observeBlendingGlassChange(lifted, structureChanged: true) }
        }
    }
    weak var liftHost: CALayer?
    var presentations: [ObjectIdentifier: LoomHostedPresentation] = [:] { didSet { noteRoutes() } }
    var presentationRoutesChanged = false
    var raised: [ObjectIdentifier: LoomRaisedAnchor] = [:] { didSet { noteRoutes() } }
    var raisedHost: (() -> CALayer?)?, loweredHost: (() -> CALayer?)?, scrollRaisedHost: ((Element) -> CALayer?)?
    var raisedClipsToRoot = true
    var lowered: [ObjectIdentifier: LoomRaisedAnchor] = [:] { didSet { noteRoutes() } }
    var raisedScrollHost: ((Element) -> CALayer?)?
    var scrollRaised: [ObjectIdentifier: LoomRaisedAnchor] = [:] { didSet { noteRoutes() } }
    var overMedia = LoomOverMediaMarks() { didSet { noteRoutes() } }
    private(set) var routesRaised = false
    private(set) var hostsLeaveTheirTree = false

    private func noteRoutes() {
        routesRaised = !raised.isEmpty || !scrollRaised.isEmpty || !overMedia.isEmpty
        hostsLeaveTheirTree = !raised.isEmpty || !lowered.isEmpty || !presentations.isEmpty
    }
    var liftsOverMedia = false
    let followHub = LoomFollowHub()
    private(set) lazy var pausedLayers = NSHashTable<CALayer>.weakObjects()
    var collectsCreated = false
    var createdSincePause: [LoomLayer] = []
    var inactivePauseMark: UInt32 = 0
    weak var reorderGap: CALayer?
    var slideCurve: LoomCurve?
    var slideSerial = 0
    var controls: [ObjectIdentifier: Element] = [:]
    var mediaFrames: [ObjectIdentifier: (frame: CGRect, host: CALayer)] = [:]
    private static let defaultNativeKinds: Set<NodeKind> = [.searchField, .tokenField]
    var nativeKinds = LoomPageLayers.defaultNativeKinds {
        didSet { plainViews.host(nativeKinds) }
    }
    private(set) var plainViews = LoomPlainViews(hosting: LoomPageLayers.defaultNativeKinds)

    @inline(__always) func hostsNative(_ kind: NodeKind) -> Bool { plainViews.hosts(kind) }
    var composer: LoomTransformComposer?
    var pluginsMoveGlass = false {
        didSet {
            guard pluginsMoveGlass != oldValue else { return }
            for group in liveGlassGroups.values where group.blends { group.membershipDirty = true }
        }
    }
    var navigating = false
    private(set) var rowShifts: [ObjectIdentifier: CGFloat] = [:]

    func rowShift(_ id: ObjectIdentifier) -> CGFloat? { rowShifts[id] }
    func addRowShift(_ id: ObjectIdentifier, _ d: CGFloat) { rowShifts[id, default: 0] += d }
    func setRowShift(_ id: ObjectIdentifier, _ d: CGFloat) { rowShifts[id] = d }
    func clearRowShifts() { rowShifts.removeAll(keepingCapacity: true) }

    var compensateShifts = false, holdsRowPlacement = false, quietAppears = false
    var contentResiduals: [ObjectIdentifier: CGFloat] = [:]
    var restingRows = LoomRestingRows()
    var scrolls: [ObjectIdentifier: Element] = [:]
    var rigidListRows = false
    var textSystem: TextSystem?
    var pointerTransforms: LoomPointerTransforms?
    var scrollerInsets = NSEdgeInsets()
    weak var hoverTarget: Element?, pressTarget: Element?, hoverBackground: Element?
    private(set) lazy var statefulTargets = NSHashTable<Element>.weakObjects()
    var onPagerSettled: ((Element) -> Void)?, holdsInput: ((Element) -> Bool)?
    var pagers = false
    var touchedPanels: [Element] = []

    var glassPoolBox = LoomGlassPoolBox()
    var glassPool: [LoomGlassKey: [LoomGlass]] { get { glassPoolBox.items } set { glassPoolBox.items = newValue } }
    private(set) lazy var hostedGlassPool = LoomHostedGlassPool<LoomHostedGlassSlot>()
    var metalGlass = LoomMetalGlassBoard()
    var glassVisible: CGRect?, hostedGlassChecked: CGRect?
    var hostedGlassTravel: CGFloat = 0
    var hostedGlassScrolls: [ObjectIdentifier: CGPoint] = [:]
    private(set) lazy var parkedHostedGlass = NSMapTable<LoomLayer, Element>.weakToWeakObjects()
    private(set) lazy var liveHostedGlass = NSMapTable<LoomLayer, Element>.weakToWeakObjects()
    var glassFactory: LoomGlassFactory?, glassGroupFactory: LoomGlassGroupFactory?
    private(set) lazy var glassTierPool = LoomGlassTierPool<LoomGlassTier>()
    var liveGlassGroups: [ObjectIdentifier: LoomHostedGlassGroupSlot] = [:]
    var blendingGlassGroupCount = 0
    lazy var blendingGlassContexts = NSMapTable<Element, LoomBlendingGlassContext>.weakToStrongObjects()
    var materialPool: [LoomMaterialKey: [LoomMaterial]] = [:]
    private(set) lazy var followingMaterials = NSHashTable<LoomMaterial>.weakObjects()
    func blendingGlassRole(_ e: Element) -> LoomBlendingGlassRole {
        let id = ObjectIdentifier(e)
        return LoomBlendingGlassRole(e, in: (hostView as? LoomView)?.runtime.document,
                                     isRaised: raised[id] != nil || lowered[id] != nil || scrollRaised[id] != nil || lifted === e)
    }

    var glassMotionPassStart: CFTimeInterval?
    var pendingBlendingGlass: [(layer: LoomLayer, slot: LoomHostedGlassSlot, spec: LoomGlassSpec)] = []
    var glassPlacementClock: () -> CFTimeInterval = CACurrentMediaTime
    var scheduleGlassPlacement: (CFTimeInterval, DispatchWorkItem) -> Void = { delay, work in
        DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: work)
    }

    var onMediaPlaybackEvent: ((Element, Value) -> Void)?
    private(set) lazy var spoilerLayers = NSHashTable<TextLayer>.weakObjects()
    lazy var emojiLayers = NSHashTable<LoomInlineEmoji>.weakObjects()
    private(set) lazy var inlineMediaLayers = NSHashTable<LoomInlineEmoji>.weakObjects()
    private(set) var playingHosts: [LoomLayer] = []
    private(set) lazy var dataHostedLayers = NSHashTable<LoomLayer>.weakObjects()
    private(set) lazy var activeHosts = NSHashTable<LoomLayer>.weakObjects()
    var activeSlack: HostedPlaybackSlack?, idleSlack: HostedPlaybackSlack?
    var unplacedHosts: [LoomLayer] = []
    private(set) lazy var motionHosts = NSHashTable<LoomLayer>.weakObjects()
    var layerHostShown = false
    private(set) lazy var viewportPlaybackHosts = NSHashTable<LoomLayer>.weakObjects()
    var hostedStartDwell: CFTimeInterval = 0
    var hostedStartBudget = Int.max, hostedStartScans = 0
    var hostedScrollVelocity = CGPoint.zero
    var heldHostedStarts = false
    var hostedStartClock: () -> CFTimeInterval = CACurrentMediaTime
    var nativePlayback: [ObjectIdentifier: NativePlayback] = [:]
    var playsInBackgroundWindow = false, backgroundPlayback = false
    var hasPlayableMedia: Bool { inlineMediaLayers.count > 0 || playingHosts.count > 0 || viewportPlaybackHosts.count > 0 || !nativePlayback.isEmpty }
    var onInlineMedia: (() -> Void)?

    func inlineMediaAdded() { onInlineMedia?() }

    func leavesBeforeFirstFrame(_ rect: CGRect, visible: CGRect) -> Bool {
        LoomHostedStarts.leaves(rect, visible: visible, velocity: hostedScrollVelocity)
    }

    func addPlayingHost(_ l: LoomLayer) {
        guard l.playingHostIndex == nil else { return }
        l.hostedGeneration = -1
        l.playingHostIndex = playingHosts.count
        playingHosts.append(l)
    }

    func removePlayingHost(_ l: LoomLayer) {
        guard let i = l.playingHostIndex else { return }
        l.playingHostIndex = nil
        if !unplacedHosts.isEmpty { unplacedHosts.removeAll { $0 === l } }
        let last = playingHosts.removeLast()
        guard last !== l else { return }
        playingHosts[i] = last
        last.playingHostIndex = i
    }

    func updateInlinePlayback(visible: CGRect?, attachedViewport: CGRect? = nil) {
        if viewportPlaybackHosts.count > 0 { updateViewportHostedPlayback(visible: attachedViewport) }
        if playingHosts.count > 0 { updateHostedPlayback(visible: visible) }
        for media in inlineMediaLayers.allObjects {
            guard let layer = media.parent, media.hasMedia else { inlineMediaLayers.remove(media); continue }
            media.updatePlayback(visible: backgroundPlayback ? nil : visible) { layer.convert($0, to: root) }
        }
    }

    private(set) lazy var glassWaves = NSHashTable<GlassWaveLayer>.weakObjects()
    private(set) lazy var fireTimers = NSHashTable<FireTimerLayer>.weakObjects()
    var fireTimersVisible = false {
        didSet {
            guard fireTimersVisible != oldValue else { return }
            for f in fireTimers.allObjects { f.visible = fireTimersVisible }
            for w in glassWaves.allObjects { w.visible = fireTimersVisible }
        }
    }

    func adopt(_ w: GlassWaveLayer) {
        glassWaves.add(w)
        w.state.frameDriver = frameDriver
        w.visible = fireTimersVisible
    }

    func adopt(_ f: FireTimerLayer) {
        fireTimers.add(f)
        f.view = hostView as? LoomView
        f.visible = fireTimersVisible
    }
    var mediaDust: NSHashTable<LoomMediaDustLayer>?, particleEmitters: NSHashTable<LoomEmitterLayer>?
    var dustFrozen = false {
        didSet {
            guard dustFrozen != oldValue else { return }
            (hostView as? LoomView)?.rustPage?.surfaceChanged()
            for t in spoilerLayers.allObjects { t.dustFrozen = dustFrozen }
            for d in mediaDust?.allObjects ?? [] { d.windowFrozen = dustFrozen }
            for emitter in particleEmitters?.allObjects ?? [] { SpoilerDust.freeze(emitter, dustFrozen) }
        }
    }

    init(theme: LoomTheme, root: CALayer) {
        self.theme = theme
        self.root = root
        LoomCaches.watchMemoryPressure()
    }

    deinit {
        for host in playingHosts + viewportPlaybackHosts.allObjects { unhost(host) }
        for emoji in emojiLayers.allObjects { emoji.removeAll() }
        ImageLayer.endRequests(under: root)
        LoomLayerTransaction.still { Self.dismantle(root) }
    }

    static func dismantle(_ layer: CALayer) {
        guard let sublayers = layer.sublayers else { return }
        let hosted = (layer as? LoomLayer)?.hosted?.layer
        for s in sublayers where s !== hosted { dismantle(s) }
        layer.sublayers = nil
    }

    var grid: LoomInterfaceScale { LoomInterfaceScale(factor: interfaceScale, density: scale) }

    func snap(_ r: CGRect) -> CGRect { loomSnapPixels(r, scale: scale) }

    func resizeRoot(_ frame: CGRect) {
        guard root.frame != frame else { return }
        LoomLayerTransaction.still { root.frame = frame }
        updatePostponedImages()
    }

    func isLifted(_ e: Element) -> Bool { lifted.map { LoomShakeMotion.isDescendant(e, of: $0) } == true }

    func presentationHost(for element: Element) -> LoomPresentationHost? {
        LoomPresentationPlan.route(around: element, in: presentations, outermost: false)?.host
    }

    func layerFrame(_ e: Element, in target: CALayer) -> CGRect? {
        guard let l = e.renderObject as? CALayer, l.superlayer != nil else { return nil }
        return l.convert(l.bounds, to: target)
    }

    func contentFrame(_ e: Element, in host: CALayer? = nil) -> CGRect? {
        guard e.kind == .media, let entry = mediaFrames[ObjectIdentifier(e)] else { return nil }
        if let host, entry.host !== host { return entry.host.convert(entry.frame, to: host) }
        return entry.frame
    }

    func contentFrame(_ e: Element, convertedTo target: CALayer) -> CGRect? { contentFrame(e, in: target) }

    func contentFrameInRoot(_ e: Element) -> CGRect? {
        guard e.kind == .media, let entry = mediaFrames[ObjectIdentifier(e)] else { return nil }
        return frameInRoot(entry.frame, in: entry.host)
    }

    func layerFrameInRoot(_ e: Element) -> CGRect? {
        guard let l = e.renderObject as? CALayer, l.superlayer != nil else { return nil }
        return frameInRoot(l.bounds, in: l)
    }

    private func frameInRoot(_ frame: CGRect, in layer: CALayer) -> CGRect {
        if !raised.isEmpty || !lowered.isEmpty, let r = raisedFrame(layer, frame: frame) { return r }
        if !scrollRaised.isEmpty, let r = scrollRaisedFrame(layer, frame: frame) { return r }
        if LoomShaders.live > 0, let r = shadedFrameInRoot(layer, frame: frame) { return r }
        return layer.convert(frame, to: root)
    }

    static let residualPrefix = "loom.residual."
    func addResidual(_ l: CALayer, from: CGPoint, to: CGPoint, oldSize: CGSize, newSize: CGSize, curve: LoomCurve) {
        guard var motion = LoomResidualMotion(from: from, to: to, oldSize: oldSize, newSize: newSize) else { return }
        let flagged = (l as? LoomLayer)?.mayMove ?? true
        (l as? LoomLayer)?.mayMove = true
        if flagged, let keys = l.animationKeys(), keys.count >= LoomMotionLayer.residualFoldLimit {
            var residuals: [(String, CABasicAnimation)] = []
            var foreign = false
            for k in keys {
                guard let a = l.animation(forKey: k) as? CABasicAnimation else { continue }
                if k.hasPrefix(LoomPageLayers.residualPrefix) { residuals.append((k, a)) } else if LoomResidualMotion.disturbs(a.keyPath) { foreign = true }
            }
            if !foreign && residuals.count >= LoomMotionLayer.residualFoldLimit {
                let now = l.convertTime(CACurrentMediaTime(), from: nil)
                for (k, a) in residuals {
                    let left = CGFloat(1 - LoomResidualCurve.progress(a, elapsed: LoomResidualMotion.elapsed(since: a.beginTime, now: now)))
                    switch a.keyPath {
                    case "position":
                        if let p = (a.fromValue as? NSValue)?.pointValue { motion.fold(offset: p, left: left) }
                    case "bounds.size.height":
                        motion.fold(height: CGFloat((a.fromValue as? NSNumber)?.doubleValue ?? 0), left: left)
                    case "bounds.size.width":
                        motion.fold(width: CGFloat((a.fromValue as? NSNumber)?.doubleValue ?? 0), left: left)
                    default:
                        break
                    }
                    l.removeAnimation(forKey: k)
                }
            }
        }
        if motion.moves {
            slideSerial &+= 1
            let anim = curve.delay == 0
                ? LoomSharedMove.additivePosition.animation(from: NSValue(point: motion.offset), curve: curve)
                : curve.animation(keyPath: "position", from: NSValue(point: motion.offset), to: NSValue(point: .zero), additive: true)
            l.add(anim, forKey: LoomPageLayers.residualPrefix + String(slideSerial))
        }
        if motion.changesHeight {
            slideSerial &+= 1
            l.add(curve.animation(keyPath: "bounds.size.height", from: NSNumber(value: Double(motion.growth.height)), to: NSNumber(value: 0), additive: true), forKey: LoomPageLayers.residualPrefix + String(slideSerial))
        }
        if motion.changesWidth {
            slideSerial &+= 1
            l.add(curve.animation(keyPath: "bounds.size.width", from: NSNumber(value: Double(motion.growth.width)), to: NSNumber(value: 0), additive: true), forKey: LoomPageLayers.residualPrefix + String(slideSerial))
        }
    }

    func slideAdditively(_ l: CALayer, from: CGPoint, to: CGPoint, curve: LoomCurve) {
        (l as? LoomLayer)?.mayMove = true
        let a = curve.animation(keyPath: "position", from: NSValue(point: CGPoint(x: from.x - to.x, y: from.y - to.y)), to: NSValue(point: .zero), additive: true)
        slideSerial &+= 1
        l.add(a, forKey: "loom.slide.\(slideSerial)")
    }

    var prefersSharedTextRasters = false
    weak var images: LoomImageSource? {
        didSet { if images !== oldValue { imageHandoff.removeAll() } }
    }

    var imageHandoff = LoomImageHandoff<Any>()

    func handedOffImage(for key: LoomSourceImageKey, source: LoomImageSource) -> Any? {
        guard !imageHandoff.isEmpty, source === images else { return nil }
        return imageHandoff.contents(for: key, identity: source.contentIdentity(key.name))
    }

    func handedOffResize(for key: LoomSourceImageKey, source: LoomImageSource) -> (key: LoomSourceImageKey, contents: Any)? {
        guard !imageHandoff.isEmpty, source === images else { return nil }
        return imageHandoff.otherSize(of: key, identity: source.contentIdentity(key.name))
    }

    private lazy var pendingImages = NSHashTable<ImageLayer>.weakObjects()
    private(set) var hasPendingImagePriorities = false

    func trackImagePriority(_ image: ImageLayer) {
        pendingImages.add(image)
        hasPendingImagePriorities = true
    }

    func untrackImagePriority(_ image: ImageLayer) {
        guard hasPendingImagePriorities else { return }
        pendingImages.remove(image)
        hasPendingImagePriorities = pendingImages.count > 0
    }

    static let imageResizePause = 0.25
    private let postponedImages = LoomPostponedImages<ImageLayer>(pause: LoomPageLayers.imageResizePause)
    private(set) var postponesImages = false
    static let shownImageLimit = 4096
    private var shownImages = Set<String>()

    var imageResizeClock: () -> CFTimeInterval = CACurrentMediaTime

    var distantImagesResize: Bool { postponedImages.resizes(at: imageResizeClock()) }

    func postpone(_ image: ImageLayer) { postponedImages.add(image) }

    private var imageCourse: (scroll: ScrollLayer, path: LoomScrollCourse, now: TimeInterval)? {
        guard let motion = (hostView as? LoomView)?.layerScroll, let (e, path) = motion.course, let scroll = e.renderObject as? ScrollLayer else { return nil }
        return (scroll, path, motion.glideTime)
    }

    func fliesPastImages(named name: String) -> Bool {
        guard !shownImages.contains(name), let (scroll, path, now) = imageCourse else { return false }
        return path.speed(at: now) * LoomPostponedImages<ImageLayer>.glance >= scroll.bounds.height
    }

    func noteShown(imageNamed name: String) {
        if shownImages.count >= Self.shownImageLimit { shownImages.removeAll(keepingCapacity: true) }
        shownImages.insert(name)
    }

    func postponingImages(_ changes: () -> Void) {
        if postponesImages { return changes() }
        postponesImages = true
        changes()
        postponesImages = false
        loadPostponedImages()
    }

    func loadPostponedImages() {
        guard !postponedImages.isEmpty else { return }
        cachedScrollLayer = nil
        let passes = imageCourse.map { scroll, path, now in
            { (image: ImageLayer) -> Bool in
                var cell: CALayer = image
                while let outer = cell.superlayer, outer !== scroll.content {
                    if cell.zPosition == 1 { return false }
                    cell = outer
                }
                guard cell.superlayer != nil, cell.zPosition != 1 else { return false }
                let frame = cell.frame
                return path.stay(from: frame.minY, to: frame.maxY, in: scroll.bounds.height, at: now) < LoomPostponedImages<ImageLayer>.glance
            }
        }
        let touched = (hostView as? LoomView)?.layerScroll?.touchedScroll != nil
        let wait = postponedImages.load(margin: createMargin, clock: imageResizeClock, passes: passes, touched: touched, isNear: { nearsViewport($0, margin: $1) }, load: { loadPostponed($0) })
        cachedScrollLayer = nil
        if let wait { schedulePostponedImages(after: wait) }
    }

    func updatePostponedImages() {
        guard !postponedImages.isEmpty else { return }
        loadPostponedImages()
        if hasPendingImagePriorities { updateImagePriorities() }
    }

    private func loadPostponed(_ image: ImageLayer) {
        guard let e = image.owner, e.renderObject === image else { return }
        image.configure(e, theme: theme)
    }

    private func schedulePostponedImages(after wait: Double) {
        let timer = Timer(timeInterval: wait, repeats: false) { [weak self] _ in
            guard let self else { return }
            if let wait = self.postponedImages.wake(clock: self.imageResizeClock) { return self.schedulePostponedImages(after: wait) }
            LoomFrameCommit.deliver { [weak self] in self?.updatePostponedImages() }
        }
        RunLoop.main.add(timer, forMode: .common)
    }

    private func nearsViewport(_ image: CALayer, margin: CGFloat) -> Bool {
        LoomImageVisibility.isNear(image, root: root, margin: margin, parent: { $0.superlayer }, placement: { inner, outer in
            if outer === root {
                return (root.bounds, inner.loomFrame(in: root))
            }
            guard let scroll = outer as? ScrollLayer, let e = scroll.owner else { return nil }
            let window: CGRect
            if cachedScrollLayer === scroll {
                window = cachedScrollWindow
            } else {
                window = scroll.presentedRect(offset: e.scrollOffset, size: scroll.bounds.size)
                cachedScrollLayer = scroll
                cachedScrollWindow = window
            }
            return (window, inner.loomFrame(in: scroll.content))
        })
    }

    func updateImagePriorities() {
        for image in pendingImages.allObjects {
            guard let owner = image.owner, let frame = layerFrameInRoot(owner),
                  image.updateViewportPriority(LoomImageVisibility.isVisible(frame, of: owner, in: root.bounds, clip: layerFrameInRoot)) else {
                pendingImages.remove(image)
                continue
            }
        }
        hasPendingImagePriorities = pendingImages.count > 0
    }
}

extension LoomPageLayers: LoomPausedLayerStore {
    func holdsPaused(_ layer: LoomPausableLayer) -> Bool { (layer as? CALayer).map(pausedLayers.contains) ?? false }

    func notePaused(_ layer: LoomPausableLayer) {
        guard let layer = layer as? CALayer else { return }
        pausedLayers.add(layer)
        if layer.superlayer is InfiniteProgressLayer, let view = hostView as? LoomView, !view.joinedWindow || view.inactivePaused,
           let cycle = layer.animation(forKey: "progressIndefinite") {
            layer.timeOffset = cycle.beginTime + InfiniteProgressMotion.pausedPhase
        }
    }
}

final class LoomGlassPoolBox {
    var items: [LoomGlassKey: [LoomGlass]] = [:]
}
