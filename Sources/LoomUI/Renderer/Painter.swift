import CLoomHost
import Foundation
import LoomCore
import LoomGeometry
#if LOOM_PORTABLE
import struct LoomUI.LoomInkScene
#endif

struct ShownChildren: Sequence, IteratorProtocol {
    private let painter: Painter
    private let parent: Element
    private let children: [Element]
    private let isSorted: Bool
    private let chooses: Bool
    private let cutting: Bool
    private let pinned: PinnedRow?
    private let step: Int
    private var index: Int

    init(painter: Painter, parent: Element, children: [Element], isSorted: Bool, backwards: Bool, cutting: Bool) {
        self.cutting = cutting
        self.painter = painter
        self.parent = parent
        self.children = children
        self.isSorted = isSorted
        pinned = isSorted ? nil : painter.pin(around: parent)
        chooses = !isSorted && (parent.kind == .fits || parent.kind.isTransparent && parent.layoutParentKind == .fits)
        step = backwards ? -1 : 1
        index = backwards ? children.count - 1 : 0
    }

    mutating func next() -> (element: Element, look: Look)? {
        while index >= 0, index < children.count {
            let child = children[index], look = painter.look(child)
            index += step
            if isSorted || pinned?.moves(child) != true && look.isShown(cutting: cutting) && (!chooses || parent.hostsChosenAlternative(child)) { return (child, look) }
        }
        return nil
    }
}

public final class Painter {
    let type: Typesetter
    let images: Images
    let animations: Animations
    let tilts: PointerTilts
    var bodies: ElementBodies? { didSet { tilts.bodies = bodies } }
    let cubes: Cubes
    let transitions: Transitions
    public var palette: Palette { type.palette }
    public var scale: CGFloat = 1
    var time = 0.0 {
        didSet {
            active = isActive()
            dustClock.move(to: time, runs: active)
        }
    }
    var isActive: () -> Bool = { RenderWindows.current.isActive }
    private var active = false
    private var dustClock = PausableTime()
    private var turnedSparks = TurnedSparks()
    private var concealed: [Concealed] = [] { didSet { settle() } }
    var leavesOutProtected = false { didSet { settle() } }

    private struct Concealed { weak var element: Element? }

    func conceal(_ e: Element, _ hidden: Bool) {
        let wasHidden = concealed.contains { $0.element === e }
        concealed.removeAll { $0.element == nil || $0.element === e }
        if hidden {
            concealed.append(Concealed(element: e))
            if !externalGlassPresses.isEmpty {
                externalGlassPresses = externalGlassPresses.filter { _, press in
                    press.element.map { !below(e, $0) } == true
                }
            }
        }
        if hidden != wasHidden { rows.removeAll() }
    }
    var concealedElements: [Element] { concealed.compactMap(\.element) }

    func canPressGlass(_ element: Element, in root: Element) -> Bool {
        guard !element.kind.isTransparent, element.kind != .segments, !element.frame.isEmpty else { return false }
        var current = element
        while true {
            guard !current.style.hidden, scrollPaths?.shift(of: current, look(current).scrollPath, on: .zero)?.opacity ?? Double(current.style.opacity) > 0,
                  !concealed.contains(where: { $0.element === current }) else { return false }
            if current === root { return true }
            guard let parent = current.parent, parent.children.contains(where: { $0 === current }),
                  parent.hostsChosenAlternative(current) else { return false }
            current = parent
        }
    }

    var dustLimit: Int?
    private(set) var particleOverlays: [ObjectIdentifier: ParticleOverlay] = [:]
    var effectClocks: [ObjectIdentifier: EffectClock] = [:]
    private weak var shaded: Element?
    var themePattern: (image: LoomPixelImage, picture: OwnedDerivedImage, turn: Int)?
    private var window = CGRect.zero
    private(set) var screen = CGSize.zero
    var below: CGFloat = 0
    var wallpapers: [ObjectIdentifier: WallpaperMotion] = [:]
    var wallpaperPictures: [WallpaperMotion.PictureKey: WallpaperMotion.Picture] = [:]
    let portableFills: PortableFills
    public var hovered: Element?
    var focusRing: (() -> (frame: CGRect, radius: CGFloat)?)?
    weak var ringed: Element?
    var overlays: ((Canvas) -> Double?)?
    var flights: Flights? { didSet { settle() } }
    var flightsPaint: ((Canvas) -> Void)?
    public var pressed: Element?
    var scrub: (element: Element, fraction: Double)?
    var mediaOffset = 0.0
    var media: Double {
        get { time + mediaOffset }
        set { mediaOffset = newValue - time }
    }
    public var presses = PressScales()
    var ripples = Ripples()
    var shakes = Shakes() { didSet { settle() } }
    var pulses = Pulses()
    var lights = RevealLights()
    let rowMoves = RowMoves()
    private weak var followed: LoomLayoutSession?
    private var exactFrames: Set<String> = []
    weak var carriedRow: Element?
    public var field: Field?
    var selection: TextSelection?
    var textDrag: TextDrag?
    var fieldDrop: (field: Field, spot: FieldSpot)?
    var selectionInk: ((Element) -> Ink?)?
    var mountEmoji: (([InlineEmoji.Item], Element, CGPoint, Ink?) -> (() -> [InlineEmoji.Picture?])?)?
    private var shownEmoji: InlineEmoji?
    var found: [ObjectIdentifier: [FoundMark]] = [:]
    var reorder: Reorder?
    private var liftedCanvas: Canvas?
    var holdsRaised = false
    private(set) var scrollPlanes: Set<RaisedPlane> = []
    var overMedia: [ObjectIdentifier: Element] = [:]
    var raisedPlane: ((Element) -> RaisedPlane?)?
    var holdsContent = false
    var isStage = false
    private var held: [Held] = []
    private var lifted: [Held] = []
    private var front: (root: Element, canvas: Canvas)?
    private var raisedBefore: Int?
    private var wholeOpacity = 1.0
    private var heldClips: [Held.Clip] = []
    var presentedElements: (() -> [Element])?
    private var presented: Set<ObjectIdentifier> = [] { didSet { settle() } }
    private var isPresenting = false
    private var awaitsRaised = false
    private var beganAhead = false
    var asksFrame: (Double) -> Void = { RenderWindows.current.wake(after: $0) }

    final class RaisedParts { fileprivate var held: [Held] = [] }

    fileprivate struct Held {
        typealias Clip = (canvas: Canvas, bounds: CGRect, radii: Radii)
        let element: Element
        let canvas: Canvas
        let visible: Area
        let clips: [Clip]
        let opacity: Double
        var plane = RaisedPlane.view
    }
    private var hidesDividers = false
    private var isCalm = false
    private var isSettled = true
    private var skipsContainers = false
    private var replays = false
    var reusesRows = true
    var reusesChildren = true
    var restsDirectly = true
    private(set) var listed = 0
    private(set) var rested = 0
    var rows: [ObjectIdentifier: RowRecording] = [:]
    var recording: RowRecording?
    var spoils = 0
    var culls = 0
    var replayed = 0
    public var watch: DrawingWatch?
    var lively: Set<ObjectIdentifier> = []
    private var documentOnly = false
    var layers: [ObjectIdentifier: (element: Element?, parts: [LayerPart], isSeen: Bool)] = [:]
    var dusts: [String: LayerPart] = [:]
    var artworks: [String: UInt32] = [:]
    var rowsShown = 0
    var isListing = false
    var ancestry: (parent: ObjectIdentifier, turn: Int, isHovered: Bool, foreground: ColorRef?)?
    var timeEntry: TimeEntry?
    var stepThumbs: [ObjectIdentifier: StepThumb] = [:]
    var toggleDrag: LoomToggleDrag.Session?
    var toggleChoices: [ObjectIdentifier: LoomToggleChoice] = [:]
    let texts = FieldTexts()
    var hoveredChart: Element?
    var chartPointer = CGPoint.zero
    var art: ((String, Canvas, CGRect) -> Bool)?
    var menu: EditMenu? { didSet { if menu == nil, oldValue?.isReady == true { closingMenu = oldValue } } }
    var closingMenu: EditMenu?
    #if LOOM_PORTABLE
    var inkScene: LoomInkScene?
    var leftFields: [Field] = []
    #endif
    weak var leftPress: Element?
    var hoverColored: Element?
    var hoverContent: Element?
    let hoverColors: Bool
    let hasCharts: Bool
    let stateContent: Bool
    public var fades = PressFades()
    var segmentStrips: [ObjectIdentifier: SegmentStrip] = [:]
    var scrolled: (element: Element, at: Double)?
    let bar = ScrollBar()
    private(set) var strips: [ElementLink] = []
    let swipes: RowSwipes
    var spaceInks: ((Element, Value, CGFloat, CGFloat) -> [Ink])?
    let tabs: TabGroup?
    private var raisedTabs: TabGroup?
    let rowPins: RowPins?
    let scrollPaths: ScrollPaths?
    var embed: ((String, Element, Canvas, CGRect, Radii, Area) -> Bool)?
    var scene: ((Element, Canvas, CGRect, Radii, Area) -> Void)?
    var game: ((Element, Canvas, CGRect, Area) -> Bool)?
    var confetti: ((Element, Canvas) -> Void)?
    var physicsLetters: ((Element, Typesetter.Placed, Canvas, Area) -> Bool)?
    private(set) var wake: Double?
    private(set) var moves = false, scrollPlaces = 0
    private(set) var paced: Double?
    private var stands: [String: Stand] = [:]
    var voiceBlobs: UInt64 = 0
    var reducesMotion = false
    var isFixture = false
    var hostsContent: ((Element) -> Bool)?
    var trusted = true
    private var limits = LoomLimits.trusted
    var framed: ((() -> Void) -> Void)?
    var replicaLimit = LoomReplicas.limit(.app)
    var silhouetteLimit: CGFloat = 64
    var wall: () -> Double = { Shot.wall }
    var fireTimerEvents: [(Element, Int32, FireTimerEvent)] = []
    let mediaPlayers = MediaPlayers()

    var followsPointer = false
    var changingNodes: [Bool] = []
    var swappingNodes: [Bool] = []
    var nativeControls: Set<NodeKind> = []
    private(set) var turn = 0
    var oldestTurn: Int { flights == nil && held.isEmpty && lifted.isEmpty && presented.isEmpty ? turn : turn - 1 }
    private(set) var contentSteps = 0
    let glass = GlassRenderer()
    let glassLabels = GlassLabels()
    var swells: [ObjectIdentifier: PressGlass] = [:] { didSet { settle() } }
    var externalGlassPresses: [ObjectIdentifier: ExternalGlassPress] = [:] { didSet { settle() } }
    var externalGlassPressTime = 0.0
    var segmented: [ObjectIdentifier: SegmentedGlass] = [:]
    var grouped: Set<ObjectIdentifier> = []
    var flatPanels = 0
    private(set) var showsGuarded = false
    private var isGuarded = false
    let clock: Clock
    let document: Document
    private let raisers: [Bool]
    private let loweredPaths: [Bool]
    private let pinsHeaders: Bool
    private let blendPaths: [Bool]
    private var usesBlend: Bool { !blendPaths.isEmpty && !isStage }
    private var isCutting: Bool?
    private let cutHolders: [Bool]
    private func mayHoldCut(_ e: Element) -> Bool { usesBlend && cutHolders[Int(e.node)] }
    private let usesMask: Bool
    private let repeats: Bool

    init(type: Typesetter, images: Images, clock: Clock = Clock(), document: Document) {
        self.document = document
        self.clock = clock
        hoverColors = document.uses(.hoverColor)
        hasCharts = document.nodes.contains { $0.kind == .chart || $0.kind == .pieChart }
        stateContent = document.uses(.hoverImage, .pressImage, .hoverTint, .pressTint)
        swipes = RowSwipes(type: type, images: images, clock: clock)
        self.type = type
        self.images = images
        animations = Animations(document)
        cubes = Cubes(document)
        tabs = TabGroup(document)
        rowPins = document.uses(.rowPin) ? RowPins() : nil
        scrollPaths = document.uses(.scrollPath) ? ScrollPaths() : nil
        tilts = PointerTilts(document, scrollPaths)
        loweredPaths = document.uses(.belowNatives) ? document.memoized("loweredPaths") { document.paths(to: document.nodes.map { $0.prop(.belowNatives) != nil }) } : []
        raisers = document.uses(.zIndex) ? document.memoized("raisers") { document.holders(of: document.nodes.map { $0.prop(.zIndex) != nil }) } : []
        pinsHeaders = document.uses(.sticky)
        blendPaths = document.uses(.blend) ? document.memoized("blendPaths") { document.paths(to: document.nodes.map { $0.prop(.blend) != nil }) } : []
        cutHolders = blendPaths.isEmpty ? [] : document.memoized("cutHolders") { document.cutHolders }
        usesMask = document.uses(.mask)
        repeats = document.uses(.replicate)
        transitions = Transitions(document, scrollPaths)
        portableFills = PortableFills(document)
    }

    func resetWake() { (wake, paced) = (nil, nil) }

    func again(_ seconds: Double) {
        spoil()
        watch?.ask(in: seconds)
        wake = min(wake ?? seconds, seconds)
    }

    func pace(_ seconds: Double) {
        spoil()
        expect(seconds)
    }

    func play(_ draw: @escaping (Double) -> Double?) {
        if let wait = refused(draw) { wait > 0 ? pace(wait) : again(1.0 / 60) }
    }

    func refused(_ draw: @escaping (Double) -> Double?) -> Double? {
        loom_part_begin()
        let wait = draw(0), part = loom_part_end(wait ?? -1) { RenderWindows.parts[RenderWindows.current.id]?[$0]?($1) ?? -1 }
        guard let wait, part > 0 else { return wait }
        RenderWindows.parts[RenderWindows.current.id, default: [:]][part] = draw
        spoil()
        return nil
    }

    private func blink(_ first: Range<Double>, _ draw: @escaping () -> Void) {
        play { [time] elapsed in
            let length = first.upperBound - first.lowerBound, (turns, phase) = modf(max(0, time + elapsed - first.lowerBound) / length)
            if turns.truncatingRemainder(dividingBy: 2) == 0 { draw() }
            return (1 - phase) * length + 0.01
        }
    }

    private func scatter(_ draw: @escaping (Double) -> Void) {
        play { [weak self, time] elapsed in
            guard let self else { return nil }
            dustClock.move(to: time + elapsed, runs: active)
            draw(dustClock.now)
            return active ? Dust.frame : nil
        }
    }

    func expect(_ seconds: Double) {
        watch?.ask(in: seconds)
        if seconds > 0.05 { wake = min(wake ?? seconds, seconds) } else { paced = min(paced ?? seconds, seconds) }
    }

    func paint(_ root: Element, size: CGSize, background: Ink, on canvas: Canvas = Canvas(), visible: Area = .everywhere) -> Double? {
        images.beginFrame()
        defer { images.endFrame() }
        (wake, paced, moves, scrollPlaces) = (nil, nil, false, 0)
        followPresented()
        (showsGuarded, isGuarded) = (false, false)
        if !beganAhead { strips.removeAll(keepingCapacity: true) }
        presses.removeSettled(at: time)
        fades.update(pressed: pressLook, at: time)
        ripples.removeSettled(at: time)
        shakes.removeSettled(at: time)
        pulses.removeSettled(at: time)
        lights.place(at: time)
        rowMoves.removeSettled(at: time)
        animations.match(in: root, leaving: !transitions.isEmpty)
        if !beganAhead {
            beginAnimations(in: size)
            turn &+= 1
        }
        beganAhead = false
        tilts.begin(at: time, reducesMotion: reducesMotion)
        defer { tilts.end() }
        cubes.begin(at: time)
        animations.reordered = reorder.flatMap { $0.drag.isActive ? $0.container : nil }
        let exact = followed?.hostRules.fractionalFrameIDs ?? []
        if exact != exactFrames { rows.removeAll() }
        exactFrames = exact
        watch?.begin(at: time)
        defer { watch?.end() }
        raisedTabs = tabs?.hasLens == true ? tabs : nil
        isCalm = tilts.isEmpty && cubes.isEmpty && swipes.isEmpty && presses.isEmpty && pressed == nil && fades.isEmpty && reorder == nil && textDrag?.isActive != true && fieldDrop == nil && tabs?.isEmpty != false && rowPins?.isFollowing != true && rowMoves.isEmpty && pulses.isEmpty
        if let trust = followed?.runtime.trust { limits = LoomLimits.of(trust) }
        transitions.begin(root, size: size, scale: scale, at: time, rests: isFixture, blurLimit: limits.blur, order: { self.ordered($0) })
        if prepareExternalGlassPresses(in: root) { again(Self.glassFrame) }
        replays = reusesRows && isCalm && swells.isEmpty && externalGlassPresses.isEmpty && ripples.isEmpty && shakes.isEmpty && bodies == nil && flights == nil
        if !transitions.isEmpty {
            isCalm = false
            again(1.0 / 60)
        }
        skipsContainers = reusesChildren && !holdsContent && transitions.isEmpty && rowMoves.isEmpty && reorder == nil && tabs?.isEmpty != false && bodies == nil && confetti == nil && externalGlassPresses.isEmpty
        startRows()
        turnedSparks = TurnedSparks()
        mediaPlayers.begin(at: time, inActiveWindow: glass.keyWindow())
        let bounds = CGRect(origin: .zero, size: size)
        window = canvas.place.bounds(bounds)
        screen = size
        canvas.fill(bounds, background)
        beginGlass()
        let look = look(root)
        liftedCanvas = nil
        hold(on: canvas)
        front = holdsContent ? (root, canvas) : nil
        if !look.hidden { draw(root, look, canvas, canvas.t.area(bounds.lowered(by: below)).shared(visible)) }
        liftRow()
        if !effectClocks.isEmpty { effectClocks = effectClocks.filter { $0.value.isNeeded } }
        let oldest = oldestTurn
        if particleOverlays.values.contains(where: { $0.turn < oldest }) {
            particleOverlays = particleOverlays.filter { $0.value.turn >= oldest }
        }
        if !wallpapers.isEmpty { wallpapers = wallpapers.filter { $0.value.turn >= oldest } }
        if let pattern = themePattern, pattern.turn < oldest { themePattern = nil }
        if !restless.isEmpty { restless = restless.filter { $0.value >= oldest } }
        if !refused.isEmpty { refused = refused.filter { $0.value.turn >= oldest } }
        if portableFills.finish(turn: oldest) { again(1.0 / 60) }
        if !holdsContent { paintFront(root, on: canvas) }
        awaitsRaised = !held.isEmpty || !presented.isEmpty
        if !swaps.isEmpty { swaps.removeAll { $0.finished(in: root, at: time) } }
        glass.end(keepingLast: oldestTurn < turn)
        if flights == nil, !awaitsRaised, lifted.isEmpty { animations.end() }
        return wake
    }

    private func paintFront(_ root: Element, on canvas: Canvas) {
        if !isRinged(held), !isRinged({ presented.contains(ObjectIdentifier($0)) }) { paintRing(on: canvas) }
        rowMoves.paint(on: canvas, at: time)
        if let next = overlays?(canvas) { again(next) }
        flightsPaint?(canvas)
        editMenus(on: canvas)
    }

    private func paintRing(on canvas: Canvas) {
        guard let ring = focusRing?() else { return }
        canvas.fill(ring.frame, Radii(ring.radius).clamped(ring.frame.size), nil, border: 2, borderInk: palette.ink(.token("accent"), "accent").faded(0.6))
    }

    private func isRinged(_ parts: [Held]) -> Bool {
        !parts.isEmpty && isRinged { e in parts.contains { $0.element === e } }
    }

    private func isRinged(_ holds: (Element) -> Bool) -> Bool {
        ringed.map { sequence(first: $0, next: \.parent).contains(where: holds) } == true
    }

    func paintLifted(on canvas: Canvas) {
        if let raisedBefore { held.removeSubrange(raisedBefore...) }
        raisedBefore = held.count
        paintingApart(holdingRaised: holdsRaised) {
            paint(lifted, on: canvas)
            if !isBetweenFrames, let front { paintFront(front.root, on: front.canvas) }
        }
    }

    var awaitsParts: Bool { awaitsRaised || !lifted.isEmpty }

    func finishLifted() {
        guard !lifted.isEmpty || front != nil else { return }
        (lifted, front) = ([], nil)
        if !awaitsRaised, flights == nil { animations.end() }
    }

    private func beginAnimations(in size: CGSize) {
        animations.begin(at: time, mediaOffset: mediaOffset, size: size, tracking: followsPointer)
        followsPointer = false
    }

    func beginAhead(in size: CGSize, at time: Double) {
        self.time = time
        strips.removeAll(keepingCapacity: true)
        beginAnimations(in: size)
        turn &+= 1
        (beganAhead, awaitsRaised) = (true, true)
    }

    private func followPresented() {
        let next = Set(presentedElements?().map(ObjectIdentifier.init) ?? [])
        guard next != presented else { return }
        presented = next
        rows.removeAll()
    }

    func isPresented(_ e: Element) -> Bool { presented.contains(ObjectIdentifier(e)) }

    func holdRaised(_ holds: Bool, over scrolls: Set<RaisedPlane> = []) {
        if holds != holdsRaised || scrolls != scrollPlanes { rows.removeAll() }
        (holdsRaised, scrollPlanes) = (holds, scrolls)
    }

    func plane(of e: Element) -> RaisedPlane? {
        guard e.style.aboveNatives || overMedia[ObjectIdentifier(e)] != nil else { return nil }
        guard let raisedPlane else { return .view }
        return raisedPlane(e).flatMap { $0 == .view || scrollPlanes.contains($0) ? $0 : nil }
    }

    func paintRaised(_ plane: RaisedPlane = .view, on canvas: Canvas) {
        let parts = held.filter { $0.plane == plane }
        paintingApart(holdingRaised: false) { paint(parts, on: canvas) }
        if isRinged(parts) { paintRing(on: canvas) }
    }

    func paint(_ presented: RaisedLayer.Presented, in rect: CGRect, _ radii: Radii, on canvas: Canvas) -> Bool {
        let (e, parts, seen) = (presented.element, presented.parts, showsGuarded), wasPresenting = isPresenting
        (isPresenting, showsGuarded) = (true, false)
        defer { (isPresenting, showsGuarded) = (wasPresenting, seen || showsGuarded) }
        paintingApart(holdingRaised: !presented.isForeground) {
            canvas.clipping(rect, radii) { clipped in
                let home = LoomFocusTraversal.absoluteFrame(e).origin
                func ringCanvas() -> Canvas {
                    let slid = animations.slid(e)
                    return clipped.moved(Double(rect.minX + presented.origin.x - home.x - slid.x), Double(rect.minY + presented.origin.y - home.y - slid.y))
                }
                guard !presented.isForeground else {
                    paint(parts.held, on: clipped)
                    if isRinged(parts.held) { paintRing(on: ringCanvas()) }
                    return
                }
                let look = look(e), outer = (held, wholeOpacity)
                guard !look.skipped else { return }
                (held, heldClips, wholeOpacity) = ([], [], Self.whole(clipped))
                isGuarded = sequence(first: e, next: \.parent).contains { $0.style.preventsCapture }
                _ = animated(e)
                let slid = animations.slid(e), corner = CGPoint(x: rect.minX + presented.origin.x - e.frame.minX - slid.x, y: rect.minY + presented.origin.y - e.frame.minY - slid.y)
                draw(e, look, clipped.moved(Double(corner.x), Double(corner.y)), canvas.t.area(rect), raised: !e.style.aboveNatives)
                if !isRinged(held), isRinged({ $0 === e }) { paintRing(on: ringCanvas()) }
                parts.held = held
                (held, wholeOpacity) = outer
            }
        }
        return showsGuarded
    }

    private func paintingApart(holdingRaised: Bool, _ body: () -> Void) {
        let outer = (wake, paced, holdsRaised, holdsContent, replays, isGuarded, heldClips)
        (wake, paced, holdsRaised, holdsContent, replays) = (nil, nil, holdingRaised, false, false)
        defer {
            if !isBetweenFrames {
                if let wake { asksFrame(wake) }
                if let paced { RenderWindows.current.pace(paced) }
            }
            (wake, paced, holdsRaised, holdsContent, replays, isGuarded, heldClips) = outer
        }
        body()
    }

    private func paint(_ parts: [Held], on canvas: Canvas) {
        func draw(_ part: Held, through clips: ArraySlice<Held.Clip>) {
            guard let clip = clips.first else {
                var own = part.canvas
                (own.alpha, own.fade) = (canvas.alpha * part.opacity, canvas.fade)
                return self.draw(part.element, look(part.element), own, part.visible, raised: true)
            }
            clip.canvas.clipping(clip.bounds, clip.radii) { _ in draw(part, through: clips.dropFirst()) }
        }
        for part in parts {
            isGuarded = sequence(first: part.element, next: \.parent).contains { $0.style.preventsCapture }
            heldClips = part.clips
            draw(part, through: part.clips[...])
        }
        liftRow()
    }

    func hold(on canvas: Canvas) {
        (held, lifted, heldClips, raisedBefore) = ([], [], [], nil)
        wholeOpacity = Self.whole(canvas)
    }

    private static func whole(_ canvas: Canvas) -> Double {
        let opacity = canvas.alpha * canvas.fade
        return opacity > 0 ? opacity : 1
    }

    func finishRaised() {
        guard awaitsRaised, !isBetweenFrames else { return }
        (held, awaitsRaised, beganAhead) = ([], false, false)
        if flights == nil { animations.end() }
    }

    func takeFireTimerEvents() -> [(Element, Int32, FireTimerEvent)] {
        defer { fireTimerEvents.removeAll(keepingCapacity: true) }
        return fireTimerEvents
    }

    func lift(_ e: Element, on canvas: Canvas, _ visible: Area, isStretched: Bool) {
        isGuarded = sequence(first: e, next: \.parent).contains { $0.style.preventsCapture }
        defer { isGuarded = false }
        let start = stage
        if isStretched, canvas.turned(visible, { draw(e, look(e), $0, $1, raised: true) }) { return }
        rewind(to: start)
        draw(e, look(e), canvas, visible, raised: true)
    }

    func betweenFrames(holdingRaised: Bool = false, holdingContent: Bool = false, documentOnly: Bool = false, embed inner: ((String, Element, Canvas, CGRect, Radii, Area) -> Bool)?, _ draw: () -> Void) {
        let kept = (wake, paced, showsGuarded, strips, flights, embed, replays, skipsContainers, isBetweenFrames, holdsRaised, holdsContent, self.documentOnly)
        (flights, embed, replays, skipsContainers, isBetweenFrames, holdsRaised, holdsContent, self.documentOnly) = (nil, inner, false, false, true, holdingRaised, holdingContent, documentOnly)
        draw()
        (wake, paced, showsGuarded, strips, flights, embed, replays, skipsContainers, isBetweenFrames, holdsRaised, holdsContent, self.documentOnly) = kept
    }

    func picture(_ e: Element, on canvas: Canvas) {
        let look = look(e), size = e.layerFrame.size, bounds = CGRect(origin: .zero, size: size)
        let kept = (bendCapture, blurDepth, maskOwner, shaded, isGuarded, hidesDividers, isListing), outer = (wake, paced)
        (bendCapture, blurDepth, maskOwner, shaded, isGuarded, hidesDividers, isListing) = (.idle, 0, nil, nil, false, false, false)
        var asked = outer
        (framed ?? { [self] in betweenFrames(embed: nil, $0) }) { [self] in
            (wake, paced) = (nil, nil)
            let shown = animated(e), radii = e.kind == .circle ? look.radii(e, size) : shown?.radii.clamped(size) ?? look.radii(e, size)
            compose(e, look, shown, canvas, bounds, radii, resting: canvas.place, Area(bounds))
            asked = (wake, paced)
        }
        (bendCapture, blurDepth, maskOwner, shaded, isGuarded, hidesDividers, isListing) = kept
        [asked.0, asked.1].compactMap { $0 }.forEach(expect)
    }

    public func look(_ e: Element) -> Look {
        let kept = e.renderObject, blurLimit = Double(limits.blur)
        if let known = (kept as? Look), known.stamp == e.styleStamp, known.palette == type.looks, known.blurLimit == blurLimit {
            known.follow(session: type.surface)
            return known
        }
        let made = Look(e, palette, type.looks, blurLimit: blurLimit)
        made.follow(session: type.surface)
        if kept == nil || kept is Look { e.renderObject = made }
        made.checkmark = (kept as? Look)?.checkmark
        made.slide = (kept as? Look)?.slide
        if made.path != nil { made.pathText = (kept as? Look)?.pathText }
        if LoomSeekBar.isLinear(e) { made.linear = (kept as? Look)?.linear }
        if e.kind == .codeField { made.fieldContent = (kept as? Look)?.digits ?? CodeDigits(e) }
        if e.kind == .tokenField { made.fieldContent = (kept as? Look)?.fieldContent }
        if changingNodes.indices.contains(Int(e.node)), changingNodes[Int(e.node)] { made.changes = (kept as? Look)?.changes ?? ShownContent(e) }
        made.roll = (kept as? Look)?.roll
        made.tiles = (kept as? Look)?.tiles
        made.pause = (kept as? Look)?.pause ?? made.pause
        if e.kind == .image, e.style.holdsFirst {
            let first = (kept as? Look)?.first
            made.first = first?.link === e.link ? first : FirstPicture(e)
        }
        made.asked = (kept as? Look)?.asked
        if swappingNodes.indices.contains(Int(e.node)), swappingNodes[Int(e.node)] { made.children = (kept as? Look)?.children ?? SwappedChildren(e) }
        return made
    }

    func showsPlainly(_ e: Element) -> Bool { showsAll(e) && !raises(e) }

    private func leadsBelow(_ e: Element) -> Bool { !loweredPaths.isEmpty && loweredPaths[Int(e.node)] && !e.kind.isScroll && !e.isLazy }

    private func raises(_ e: Element) -> Bool { !raisers.isEmpty && raisers[Int(e.node)] && e.raisesChildren }

    func showsAll(_ e: Element) -> Bool {
        switch e.kind {
        case .fits, .hscroll: return false
        case .forEach, .conditional, .group, .bind: return e.layoutParentKind != .fits && pin(around: e) == nil
        default: return !e.hasPinnedHeaders
        }
    }

    func shownChildren(_ e: Element, backwards: Bool = false, cutting: Bool = false) -> ShownChildren {
        let isSorted = e.isPager || raises(e) || rowMoves.hasLifts
        return ShownChildren(painter: self, parent: e, children: isSorted ? ordered(e, cutting: cutting) : e.children, isSorted: isSorted, backwards: backwards, cutting: cutting)
    }

    static func pose(_ e: Element, _ bodies: ElementBodies?) -> Affine {
        let turned = e.clickTurnFrame, own = pose(e, in: turned, bodies)
        return turned.origin == e.frame.origin ? own : Affine.translation(Double(e.frame.minX - turned.minX), Double(e.frame.minY - turned.minY)).then(own)
    }

    private static func pose(_ e: Element, in rect: CGRect, _ bodies: ElementBodies?) -> Affine {
        if let placed = bodies?.placement(of: e) { return placed.pose(Turn(e), rect) }
        return Cubes.Face(e)?.pose(rect) ?? Turn(e).pose(rect)
    }

    func pose(_ e: Element, _ turn: Turn?, _ frame: CGRect) -> Affine {
        guard let turn else { return Self.pose(e, in: frame, bodies) }
        return bodies?.placement(of: e)?.pose(turn, frame) ?? turn.pose(frame)
    }

    static func pose(_ e: Element, _ bodies: ElementBodies?, _ paths: ScrollPaths?) -> Affine {
        paths?.placed(e, pose(e, bodies), by: LoomScrollPath(e), in: e.frame) ?? pose(e, bodies)
    }

    static func window(_ e: Element, _ bodies: ElementBodies? = nil, _ paths: ScrollPaths? = nil) -> Affine {
        var pose = pose(e, bodies, paths), child = e
        while let x = child.parent {
            pose = pose.pinned(child, in: x).inside(x, bodies)
            if !x.kind.isTransparent { pose = pose.then(self.pose(x, bodies, paths)) }
            child = x
        }
        return pose
    }

    static func content(_ e: Element, _ bodies: ElementBodies?, _ paths: ScrollPaths?) -> Affine {
        Affine().inside(e, bodies).then(window(e, bodies, paths))
    }

    func pose(_ e: Element, stableAnchor: CGPoint? = nil) -> Affine {
        if let stableAnchor {
            let turned = e.clickTurnFrame
            let shift = Affine.translation(Double(e.frame.minX - turned.minX), Double(e.frame.minY - turned.minY))
            if let own = stablePanelPose(e, in: turned, anchor: shift.apply(stableAnchor)) {
                return shifted(e, turned.origin == e.frame.origin ? own : shift.then(own), in: e.frame)
            }
        }
        return shifted(e, Self.pose(e, bodies), in: e.frame)
    }

    func layer(_ e: Element, stableAnchor: CGPoint? = nil) -> Affine {
        let frame = e.layerFrame
        if let stableAnchor, let own = stablePanelPose(e, in: frame, anchor: stableAnchor) { return shifted(e, own, in: frame) }
        return shifted(e, Self.pose(e, in: frame, bodies), in: frame)
    }

    private func stablePanelPose(_ e: Element, in rect: CGRect, anchor: CGPoint) -> Affine? {
        #if !LOOM_ANDROID_DEMO
        guard let panels = bodies as? ScenePanels, !e.style.panel3d.isNull else { return nil }
        let point = CGPoint(x: anchor.x + swipes.offset(e), y: anchor.y)
        if let placed = panels.placement(of: e, stableAnchor: point) { return placed.pose(Turn(e), rect) }
        return Cubes.Face(e)?.pose(rect) ?? Turn(e).pose(rect)
        #else
        return nil
        #endif
    }

    static func tilt(_ e: Element, _ look: Look, _ bodies: ElementBodies?) -> Homography? {
        let face = Cubes.Face(e)
        guard face != nil || look.hasMatrix || e.style.rotation3D != .null, bodies?.placement(of: e) == nil else { return nil }
        let rect = e.clickTurnFrame
        guard let whole = face.map({ $0.whole(rect) }) ?? Turn(e).whole(rect) else { return nil }
        return Homography(.translation(Double(e.frame.minX - rect.minX), Double(e.frame.minY - rect.minY))).then(whole)
    }

    func inside(_ e: Element, _ look: Look, _ p: CGPoint) -> CGPoint? {
        guard let tilt = Self.tilt(e, look, bodies) else { return pose(e).inverse?.apply(p) }
        let path = scrollPaths?.shift(of: e, look.scrollPath, on: e.layerFrame.offsetBy(dx: -e.frame.minX, dy: -e.frame.minY))
        let shift = swipes.offset(e), drop = rowPins?.shift(of: e) ?? 0, from = path?.move.inverse?.apply(p) ?? p
        guard let flat = tilt.back(Double(from.x), Double(from.y) - Double(drop)), let own = (path?.scaled ?? Affine()).inverse?.apply(flat.x, flat.y) else { return nil }
        return CGPoint(x: own.x - Double(shift), y: own.y)
    }

    func isTilted(_ e: Element) -> Bool {
        sequence(first: e, next: \.parent).contains { !$0.kind.isTransparent && Self.tilt($0, look($0), bodies) != nil }
    }

    func inside(_ p: CGPoint, of e: Element) -> CGPoint? {
        var own = p
        if let parent = e.parent {
            guard let around = inside(p, of: parent), let back = Affine().pinned(e, in: parent).inside(parent, bodies).inverse else { return nil }
            own = back.apply(around)
        }
        return e.kind.isTransparent ? own : inside(e, look(e), own)
    }

    func shifted(_ e: Element, _ pose: Affine, in frame: CGRect) -> Affine {
        let offset = swipes.offset(e), placed = scrollPaths?.placed(e, pose, by: look(e).scrollPath, in: frame) ?? pose
        let own = offset == 0 ? placed : Affine.translation(Double(offset), 0).then(placed)
        return rowPins?.shift(of: e).map { own.then(.translation(0, Double($0))) } ?? own
    }

    private func gather(_ e: Element, into siblings: inout [Element], cutting: Bool) {
        let lifted = reorder.flatMap { $0.drag.isActive ? $0.loop : nil }, pinned = pin(around: e)
        for c in e.children where pinned?.moves(c) != true && look(c).isShown(cutting: cutting) && e.hostsChosenAlternative(c) {
            if !c.kind.isTransparent || c.style.zIndex != 0 || c === lifted || e === lifted { siblings.append(c) } else { gather(c, into: &siblings, cutting: cutting) }
        }
    }

    func ordered(_ e: Element, cutting: Bool = false) -> [Element] {
        var children: [Element] = []
        if e.isPager { children = e.layoutChildren.filter { e.pageAttached($0) && !look($0).skipped } } else { gather(e, into: &children, cutting: cutting) }
        let stacked = Element.stackedByDepth(children)
        guard rowMoves.hasLifts else { return stacked }
        return stacked.filter { !rowMoves.isLifted($0) } + stacked.filter(rowMoves.isLifted)
    }

    func below(_ target: Element?, _ e: Element) -> Bool {
        target.map { e === $0 || e.isDescendant(of: $0) } ?? false
    }

    private var goneForeground: ColorRef?
    private var drawsGone = false
    private var swaps: [SwappedChildren] = []
    private var swapSide: (element: Element, old: Moving?)?
    private var isBetweenFrames = false

    private func foreground(_ e: Element) -> ColorRef? { e.effectiveForeground ?? goneForeground }

    private func drawChildren(_ e: Element, _ look: Look, _ canvas: Canvas, _ bounds: CGRect, _ radii: Radii, _ visible: Area) {
        guard let children = look.children else { return drawChildren(e, canvas, visible) }
        guard let old = children.old else {
            let start = !isBetweenFrames && canvas.t.isUniform && canvas.alpha == 1 ? loom_snapshot_mark() : 0
            drawChildren(e, canvas, visible)
            if start != 0, !showsGuarded { children.range = (start, loom_snapshot_mark(), canvas.t.area(bounds)) }
            return
        }
        let calm = (isCalm, replays)
        (isCalm, replays) = (false, false)
        defer { (isCalm, replays) = calm }
        func frozen(_ c: Canvas) {
            let r = c.t.area(bounds)
            loom_snapshot_paint(old.picture.id, Float(r.left), Float(r.top), Float(r.width), Float(r.height), Float(c.alpha))
        }
        if let card = old.swap.card(at: time) {
            canvas.clipping(bounds, radii, mixes: usesBlend && blendPaths[Int(e.node)]) { face in
                if card.showsOld { frozen(face) } else { drawChildren(e, face, visible) }
                face.fill(bounds, radii, Ink(0, Double(0x3a) / 255, Double(0x80) / 255, card.shade))
            }
            return
        }
        if oldSide(e) != nil { frozen(canvas) } else { drawChildren(e, canvas, visible) }
    }

    private func oldSide(_ e: Element) -> Moving? { swapSide?.element === e ? swapSide?.old : nil }

    private func swap(_ e: Element, _ look: Look) -> (move: LoomSwapMove, progress: Double, old: LaidLook)? {
        if let children = look.children {
            if !isBetweenFrames {
                children.follow(e, laid(e, children.shown), turn: turn, at: time, reduced: reducesMotion) { elements, canvas, visible in
                    let outer = (isCalm, needsWindow, leavesOutProtected)
                    var canvas = canvas
                    (canvas.scale, canvas.frame, canvas.isFlat) = (scale, Affine(), true)
                    (isCalm, leavesOutProtected) = (false, true)
                    betweenFrames(embed: { _, element, canvas, rect, radii, _ in
                        guard let frame = children.videos[ObjectIdentifier(element)] else { return false }
                        return canvas.image(frame.id, rect, picture: rect, radii, time: 0, tint: nil)
                    }) {
                        _ = glass.capture {
                            let inner = viewed(e, canvas)
                            for (child, origin) in elements where !self.look(child).skipped {
                                let now = animated(child)?.frame.origin ?? child.layerFrame.origin
                                drawLeaving([child], of: e, inner.moved(Double(origin.x - now.x), Double(origin.y - now.y), opacity: 1), visible)
                            }
                        }
                    }
                    (isCalm, needsWindow, leavesOutProtected) = outer
                }
            }
            guard let old = children.old else { return nil }
            if !swaps.contains(where: { $0 === children }) { swaps.append(children) }
            guard !old.swap.flips else { return nil }
            return (old.swap.move, old.swap.progress(at: time), old.look)
        }
        guard e.kind == .text, e.style.counter.isEmpty, let shown = look.changes, look.path == nil, e.style.roll == .null else { return nil }
        let view = e.layerFrame.size, inner = Self.inner(CGRect(origin: .zero, size: view), look.padding)
        if let hosted = type.hosted(e) {
            if shown.show(placed(hosted, e, inner, view), ink: palette.ink(e.effectiveForeground, "text"), e, type, turn: turn, reducesMotion: reducesMotion, moves: animated(e, deferringWake: true).look != nil && animations.moves(e), splits: selection?.element !== e, at: time) { contentSteps += 1 }
            return nil
        }
        follow(placed(e, look, inner, view), e, shown)
        guard let swap = shown.swap else { return nil }
        contentSteps += 1
        return (swap.transition.move, swap.progress(at: time), swap.old.look)
    }

    private func laid(_ e: Element, _ last: LaidLook?) -> LaidLook {
        let rest = rest(of: e), lead = e.leadInLayer
        if let last, last.rest == rest, last.lead == lead { return last }
        return LaidLook(rest, lead, model(e))
    }

    private func follow(_ placed: Typesetter.Placed, _ e: Element, _ shown: ShownContent) {
        if shown.show(placed, laid(e, shown.look), e, type, turn: turn, reducesMotion: reducesMotion, moves: animated(e, deferringWake: true).look != nil && animations.moves(e), splits: e.style.glyphRange.isNull && selection?.element !== e, at: time) { contentSteps += 1 }
    }

    private func drawSides(_ e: Element, _ look: Look, _ swap: (move: LoomSwapMove, progress: Double, old: LaidLook), _ canvas: Canvas, _ visible: Area, raised: Bool) {
        let outer = (isCalm, replays, swapSide)
        (isCalm, replays) = (false, false)
        defer { (isCalm, replays, swapSide) = outer }
        let old = swap.old.moving(below: e.leadInLayer)
        var size = (animated(e, deferringWake: true).look?.frame ?? e.layerFrame).size
        if look.changes?.isEmptied == true { size.height = 0 }
        func paint(_ old: Moving?) -> (Canvas) -> Void {
            {
                self.swapSide = (e, old)
                self.drawAfresh(e, look, $0, visible, raised: raised)
            }
        }
        if swap.progress <= 0 { _ = canvas.faded { canvas in glass.capture { paint(nil)(canvas) } && false } }
        cross(swap.move, swap.progress, by: size, on: canvas, from: paint(old), to: paint(nil))
    }

    func cross(_ move: LoomSwapMove, _ progress: Double, by size: CGSize, on canvas: Canvas, from old: (Canvas) -> Void, to new: (Canvas) -> Void) {
        guard progress > 0 else { return old(canvas) }
        let poses = move.poses(at: progress, across: size), start = stage
        func paint(_ picture: (Canvas) -> Void, _ pose: LoomSwapMove.Pose) {
            let canvas = canvas.moved(pose.x, pose.y, opacity: pose.opacity), start = stage
            if pose.opacity < 1, canvas.faded({ canvas in glass.capture { picture(canvas) } }) { return }
            rewind(to: start)
            picture(canvas)
        }
        switch move {
        case .fade:
            if canvas.crossed(progress, from: { canvas in glass.capture { old(canvas) } }, to: { canvas in glass.capture { new(canvas) } }) { return }
            rewind(to: start)
            paint(old, poses.old)
            paint(new, poses.new)
        case .push:
            paint(new, poses.new)
            paint(old, poses.old)
        case .moveIn:
            paint(old, poses.old)
            paint(new, poses.new)
        }
    }

    private func drawChildren(_ e: Element, _ canvas: Canvas, _ visible: Area) {
        if let raisedTabs, e === raisedTabs.container { return drawTabs(raisedTabs, e, canvas, visible) }
        if let tabs, e === tabs.group, e === tabs.container { drawMarker(tabs, canvas) }
        drawCopies(e, canvas, visible)
    }

    func drawCopies(_ e: Element, _ canvas: Canvas, _ visible: Area) {
        guard repeats, !e.kind.isTransparent, let copies = LoomReplicas(e.style.replicate, limit: replicaLimit) else {
            return drawOnce(e, canvas, visible)
        }
        let x = Double(e.frame.width) / 2, y = Double(e.frame.height) / 2
        let step = Affine.scale(Double(copies.scale), Double(copies.scale)).then(.rotation(Double(copies.rotation))).then(.translation(Double(copies.x), Double(copies.y)))
        var place = Affine()
        let outer = isCopying
        isCopying = true
        defer { isCopying = outer }
        for copy in 0..<copies.count {
            let opacity = copies.opacity(copy)
            guard opacity > 0 else { break }
            var c = canvas
            c.t = Affine.translation(-x, -y).then(place).then(.translation(x, y)).then(canvas.t)
            c.alpha *= opacity
            animations.repeating(Double(copy) * copies.delay, through: Double(copies.count - 1) * copies.delay) { drawOnce(e, c, visible) }
            place = place.then(step)
        }
    }

    func arrive(_ e: Element, in place: @autoclosure () -> Affine) {
        guard animations.matchesViews, !drawsGone, !isBetweenFrames, !isFixture, !reducesMotion else { return }
        if animations.arrive(e, in: place(), model(e)) { transitions.drop(e) }
    }

    private func isLooped(_ container: Element, in e: Element) -> Bool {
        var container = container
        while container !== e {
            if container.kind == .forEach { return true }
            guard let next = container.parent else { return false }
            container = next
        }
        return false
    }

    private func drawOnce(_ e: Element, _ canvas: Canvas, _ visible: Area) {
        if skipsContainers, !raises(e), e.hasPinnedHeaders || showsAll(e) && !(pinsHeaders && e.kind.isTransparent), !mayHoldCut(e), !lights.lie(in: e) {
            listed += 1
            let isListed = isListing, pinned = pins(in: e)
            let moved = Set(pinned.flatMap(\.views).flatMap { $0.kind.isTransparent ? $0.layoutChildren : [$0] }.map(ObjectIdentifier.init))
            var parent = e, isInLoop = false
            defer {
                isListing = isListed
                drawPinned(pinned, canvas, visible)
            }
            for child in e.layoutChildren where !moved.contains(ObjectIdentifier(child)) {
                let look = look(child)
                guard !look.skipped else { continue }
                if replays, let own = child.parent, own !== parent { (parent, isInLoop) = (own, isLooped(own, in: e)) }
                isListing = isListed || isInLoop
                draw(child, look, canvas, visible)
            }
            for child in e.unplacedChildren { _ = look(child) }
            return
        }
        let canvas = viewed(e, canvas)
        if !rowMoves.isEmpty, rowMoves.isFading(under: e) {
            rowMoves.paint(on: canvas, at: time, under: e)
            again(1.0 / 60)
        }
        chains(in: e, canvas)
        defer {
            if lights.lie(in: e) { lights.paint(in: e, on: canvas, at: time, again: again) }
            confetti?(e, canvas)
        }
        if isCalm, showsPlainly(e), !mayHoldCut(e) {
            for child in e.children {
                let look = look(child)
                if !look.skipped { draw(child, look, canvas, visible) }
            }
            return
        }
        if let reorder, reorder.drag.isActive {
            if e === reorder.container { gap(reorder, canvas) }
            if e === reorder.loop { return drawRows(reorder, canvas, visible) }
        }
        defer {
            drawPinned(pins(in: e), canvas, visible)
            if raisedTabs == nil, let tab = tabs?.pickup, tab.layoutParent === e { draw(tab, look(tab), canvas, visible, raised: true) }
        }
        defer { drawLeaving(transitions.leaving(lastIn: e), of: e, canvas, visible) }
        guard mayHoldCut(e), holdsCut(e) else {
            let isListed = isListing
            defer { isListing = isListed }
            for (child, look) in shownChildren(e) {
                if replays, let own = child.parent { isListing = isListed || own !== e && isLooped(own, in: e) }
                draw(child, look, canvas, visible)
            }
            return
        }
        func paint(cutting: Bool) {
            let outer = isCutting
            isCutting = cutting
            defer { isCutting = outer }
            for (child, look) in shownChildren(e, cutting: cutting) {
                if look.cuts { cut(child, look, canvas, visible) } else { draw(child, look, canvas, visible) }
            }
        }
        if e.kind.isTransparent, let isCutting { return paint(cutting: isCutting) }
        let area = canvas.t.area(CGRect(origin: .zero, size: e.frame.size)).shared(visible)
        guard !area.isEmpty else { return }
        let start = stage
        let grouped = canvas.grouped(area, clears: true) {
            paint(cutting: true)
            return canvas.finish(.over)
        }
        guard !grouped else { return }
        rewind(to: start)
        paint(cutting: false)
    }

    private func drawPinned(_ pins: [PinnedRow], _ canvas: Canvas, _ visible: Area) {
        for pin in pins {
            for view in pin.views { draw(view, look(view), pin.canvas(canvas, slid: animations.scrolled.slide.y), visible) }
        }
    }

    private func holdsCut(_ e: Element) -> Bool {
        e.children.contains { child in
            let own = look(child)
            return own.cuts || child.kind.isTransparent && !own.skipped && blendPaths[Int(child.node)] && holdsCut(child)
        }
    }

    private func drawLeaving(_ elements: [Element], of host: @autoclosure () -> Element?, _ canvas: Canvas, _ visible: Area) {
        guard !elements.isEmpty else { return }
        let outer = (goneForeground, drawsGone, isListing, animations.scrolled.carry), scrolled = strips.count
        (goneForeground, drawsGone, isListing) = (host().flatMap(foreground), true, false)
        for e in elements {
            animations.scrolled.carry = transitions.carried(before: e)
            draw(e, look(e), canvas, visible, isLeaving: true)
        }
        (goneForeground, drawsGone, isListing, animations.scrolled.carry) = outer
        strips.removeSubrange(scrolled...)
    }

    private func drawRows(_ reorder: Reorder, _ canvas: Canvas, _ visible: Area) {
        for (row, look) in shownChildren(reorder.loop) {
            if row === reorder.row {
                liftedCanvas = canvas.unturned
            } else {
                var slid = canvas
                let shift = reorder.slide(of: row, at: time)
                slid.t = canvas.t.moved(Double(shift.x), Double(shift.y))
                draw(row, look, slid, visible)
            }
        }
    }

    private enum BendCapture {
        case idle, active, cancelled
    }

    private var bendCapture = BendCapture.idle
    var needsWindow = false
    private(set) var blurDepth = 0
    private var restless: [ObjectIdentifier: Int] = [:]
    private var refused: [ObjectIdentifier: (turn: Int, blends: Int)] = [:]
    private var blends = 0
    private var maskOwner: Element?
    private var isCopying = false

    private var takesRows: Bool { replays && recording == nil && !isCopying && bendCapture == .idle && blurDepth == 0 && maskOwner == nil && shaded == nil && !isGuarded && !hidesDividers }

    public func draw(_ e: Element, _ look: Look, _ canvas: Canvas, _ visible: Area, raised: Bool = false, isLeaving: Bool = false) {
        if hidesDividers, e.kind == .divider { return }
        if drawsGone, !isBetweenFrames && animations.isTaken(e) || !isLeaving && transitions.lifts(e) { return }
        if let raisedTabs, raisedTabs.holdsBack(e) { return }
        var canvas = canvas
        if canvas.isExact || !exactFrames.isEmpty { canvas.isExact = exactFrames.contains(e.style.id) }
        let (isListed, isReplaying) = (isListing, replays)
        defer { (isListing, replays) = (isListed, isReplaying) }
        if e.kind.isTransparent {
            isListing = isListed || e.kind == .forEach
            return drawChildren(e, canvas, visible)
        }
        if !raised { drawLeaving(transitions.leaving(before: e), of: e.layoutParent, canvas, visible) }
        watch?.enter(e)
        defer { watch?.leave() }
        isListing = false
        guard isListed, e.hasChildren, takesRows, canvas.t.isEven, let row = row(e) else { return drawAfresh(e, look, canvas, visible, raised: raised) }
        if isAway(row, on: canvas, visible) { return }
        guard row.fits, let setting = setting(of: e, on: canvas) else { return drawAfresh(e, look, canvas, visible) }
        guard stands(row) else {
            isListing = true
            return drawAfresh(e, look, canvas, visible)
        }
        let origin = canvas.t.apply(e.frame.origin)
        if replay(row, setting, at: origin, on: canvas, visible) { return }
        if row.setting != nil, row.age == 0 { postpone(row) }
        let isStill = row.last == origin
        row.last = origin
        guard row.resumes <= turn, isStill || canvas.t.area(e.frame).isInside(visible) else { return drawAfresh(e, look, canvas, visible) }
        record(row, setting, at: origin, on: canvas, visible) { drawAfresh(e, look, canvas, visible) }
    }

    private func settle() {
        isSettled = concealed.isEmpty && !leavesOutProtected && presented.isEmpty && flights == nil && shakes.isEmpty && swells.isEmpty && externalGlassPresses.isEmpty
    }

    private func isAtRest(_ e: Element, _ look: Look, _ canvas: Canvas) -> Bool {
        isCalm && look.isPlain && !canvas.isShifted && look.children == nil && !isGuarded && !e.rightToLeft && canvas.t.isEven && animations.leaves(e)
    }

    private func drawAtRest(_ e: Element, _ look: Look, _ canvas: Canvas, _ visible: Area) {
        let frame = e.layerFrame, leaf = !e.hasChildren, place = canvas.t.moved(frame.origin.x.native, frame.origin.y.native)
        let bounds = CGRect(origin: .zero, size: frame.size)
        if look.isFrameOnly {
            if leaf { return }
        } else if (look.clips || leaf) && !place.area(bounds).touches(visible, within: 60) {
            return cull()
        }
        var c = canvas
        c.t = place
        #if LOOM_CAPTURE
        watch?.sample(e, c.t.bounds(bounds), c.alpha)
        #endif
        if look.isFrameOnly { return drawChildren(e, c, visible) }
        paint(e, look, nil, c, bounds, look.radii(e, frame.size), resting: c.place, visible)
    }

    private func drawAfresh(_ e: Element, _ look: Look, _ canvas: Canvas, _ visible: Area, raised: Bool = false) {
        let isUndisturbed = restsDirectly && isSettled && look.changes == nil && rowMoves.isEmpty && !holdsContent && (!holdsRaised || raised || !e.style.aboveNatives && (overMedia.isEmpty || overMedia[ObjectIdentifier(e)] == nil))
        if isUndisturbed, isAtRest(e, look, canvas) {
            rested &+= 1
            return drawAtRest(e, look, canvas, visible)
        }
        drawMoving(e, look, canvas, visible, raised: raised, mayRest: !isUndisturbed)
    }

    private static func sweeps(_ t: Affine, _ bounds: CGRect, _ anchor: CGPoint, _ visible: Area, within margin: Double) -> Bool {
        let w = bounds.width * anchor.x, h = bounds.height * anchor.y
        let center = t.apply(CGPoint(x: w, y: h))
        let radius = hypot(max(abs(w), abs(bounds.width - w)), max(abs(h), abs(bounds.height - h))).native * (t.a * t.a + t.b * t.b + t.c * t.c + t.d * t.d).squareRoot()
        return Affine().area(CGRect(x: center.x - radius, y: center.y - radius, width: 2 * radius, height: 2 * radius)).touches(visible, within: margin)
    }

    private func drawMoving(_ e: Element, _ look: Look, _ canvas: Canvas, _ visible: Area, raised: Bool, mayRest: Bool) {
        if look.holdsBody, isUnseen(e) { return }
        if !raised, !isPresenting, !presented.isEmpty, isPresented(e) { return }
        if holdsRaised, !raised, !drawsGone, let plane = plane(of: e) {
            spoil()
            if canvas.isFlat, canvas.place.isStraight { needsWindow = true }
            held.append(Held(element: e, canvas: canvas, visible: visible, clips: heldClips, opacity: canvas.alpha * canvas.fade / wholeOpacity, plane: plane))
            return
        }
        let holdsParts = holdsContent
        defer { holdsContent = holdsParts }
        if holdsParts, e.style.belowNatives { holdsContent = false } else if holdsParts, !raised, !drawsGone, !leadsBelow(e) {
            spoil()
            if canvas.isFlat, canvas.place.isStraight { needsWindow = true }
            lifted.append(Held(element: e, canvas: canvas, visible: visible, clips: heldClips, opacity: canvas.alpha * canvas.fade / wholeOpacity))
            return
        }
        if let flights, flights.holdsBack(e) { return }
        if !concealed.isEmpty, concealed.contains(where: { $0.element === e }) { return }
        if leavesOutProtected, e.style.preventsCapture { return }
        if !rowMoves.isEmpty, carried(e, canvas, { drawAfresh(e, look, $0, visible, raised: raised) }) { return }
        if swapSide?.element !== e, let swap = swap(e, look) { return drawSides(e, look, swap, canvas, visible, raised: raised) }
        var canvas = look.isFractional && !canvas.isShifted ? shaken(e, canvas).anchored(above: e) : shaken(e, canvas), c = canvas
        if mayRest, swells.isEmpty, externalGlassPresses.isEmpty, isAtRest(e, look, canvas) { return drawAtRest(e, look, canvas, visible) }
        if !raised, let tabs, tabs.pickup === e { return }
        arrive(e, in: canvas.place)
        let moving = transitions.pose(e)
        if let offset = moving?.offset { canvas.t = canvas.t.moved(Double(offset.x), Double(offset.y)) }
        if raisedTabs == nil, let tabs, e === tabs.container, e !== tabs.group { drawMarker(tabs, canvas.moved(Double(e.frame.minX), Double(e.frame.minY), opacity: 1)) }
        let leaf = !e.hasChildren
        let (shown, wakeUnlessCulled) = oldSide(e).map { ($0, nil) } ?? animated(e, deferringWake: leaf)
        var culled = false
        defer { if let wakeUnlessCulled, !culled { again(wakeUnlessCulled) } }
        let swipe = swipes.swipe(e), tab = tabs?.pose(of: e, at: time), pin = rowPins?.pose(of: e, at: time)
        if tab?.moves == true || pin?.moves == true { again(1.0 / 60) }
        if look.oneSided, (shown?.turn ?? Turn(e)).facesAway { return }
        let frame = shown?.frame ?? (canvas.isShifted && !look.isFractional ? canvas.snapped(e) : e.layerFrame), side = cubes.face(e), turned = side?.face.pose(frame)
        if let side, let turned {
            if side.moving { again(1.0 / 60) }
            guard side.face.shows(turned) else { return }
        }
        let path = scrollPaths?.shift(of: e, look.scrollPath, on: CGRect(origin: .zero, size: frame.size))
        c.alpha *= pulsed(e) ?? side?.face.opacity ?? path?.opacity ?? shown?.opacity ?? look.opacity
        if let moving { c.alpha *= moving.opacity }
        if replays, moving != nil || frame.origin != e.layerFrame.origin { replays = false }
        let tilt = tilts.tilt(e, palette, type.generation)
        if let tilt {
            if tilt.moving { again(1.0 / 60) }
            guard tilt.visible else { return }
        }
        let opacity = c.alpha
        dim(e, &c)
        guard c.alpha > 0.001 || moving != nil && !drawsGone && animations.matchesViews else { return }
        var bend: Homography?
        if turned != nil || shown != nil || swipe != nil || tab != nil || pin != nil || look.moves(e) {
            let posture = shown?.turn, own = turned ?? pose(e, posture, frame), under = Affine.translation(0, Double(pin?.shift ?? 0)).then(path?.move ?? Affine()).then(canvas.t)
            c.t = (tab.map { own.then($0.pose.affine(e, frame)) } ?? own).then(under)
            if side != nil || posture?.isDeep ?? (look.hasMatrix || !e.style.rotation3D.isNull), bodies?.placement(of: e) == nil {
                let rest = (tab?.pose.affine(e, frame) ?? .scale(1, 1)).then(under)
                bend = .bend(own, side.map { $0.face.whole(frame) } ?? (posture ?? Turn(e)).whole(frame), before: rest)
            }
            if posture?.matrix != nil || look.hasMatrix, own.inverse == nil { return }
            if let path { c.t = path.scaled.then(c.t) }
        } else {
            c.t = canvas.t.moved(frame.origin.x.native, frame.origin.y.native)
        }
        let beside = swipe.map { (swipe: $0, canvas: c.opaque(opacity).moved(e.frameInLayer)) }
        if let beside {
            c.t = Affine.translation(Double(swipes.offset(e)), 0).then(c.t)
            paint(beside.swipe, under: e, on: beside.canvas, at: e.frameInLayer.then(c.t))
        }
        defer { if let beside { paint(beside.swipe, beside.canvas) } }
        if let scale = moving?.scale, scale != 1 { c.t = Self.scaled(scale, e, frame).then(c.t) }
        if let press = presses.current(e, at: time) {
            c.t = Self.scaled(press.scale, e, frame).then(c.t)
            if press.isMoving { again(1.0 / 60) }
        }
        if let tilt, let matrix = tilt.matrix {
            bend = .bend(matrix, tilt.whole, before: c.t, bend)
            c.t = matrix.then(c.t)
        }
        let resting = c.place
        if let press = externalGlassPose(e, size: frame.size) { c.t = press.then(c.t) }
        let bounds = CGRect(origin: .zero, size: frame.size)
        #if LOOM_CAPTURE
        watch?.sample(e, c.t.bounds(bounds), c.alpha)
        #endif
        let area = c.t.area(bounds)
        if !drawsGone, !isBetweenFrames, animations.matches(e), swapSide?.old == nil {
            spoil()
            animations.note(e, c.place.bounds(bounds), e.kind == .circle ? look.radii(e, frame.size) : shown?.radii.clamped(frame.size) ?? look.radii(e, frame.size))
        }
        let blur = blur(of: e, look, shown)
        if (look.clips || leaf) && look.path == nil && !area.touches(visible, within: 60 + 3 * blur * c.t.magnitude) && (bend == nil || !c.reaches(visible.wider(60 + 3 * blur * c.t.magnitude), bounds, bend)) {
            culled = animations.canSleepWhenCulled(e) || bend == nil && !look.hasMatrix && shown?.turn.matrix == nil && tilt?.matrix == nil && path == nil && bodies?.placement(of: e) == nil && !Self.sweeps(c.t, bounds, shown?.turn.anchor ?? e.style.transformAnchor, visible, within: 60 + 3 * blur * c.t.magnitude)
            return cull()
        }
        let wasGuarded = isGuarded
        isGuarded = wasGuarded || look.guarded
        defer { isGuarded = wasGuarded }
        if swapSide?.element === e || look.children?.old != nil { again(1.0 / 60) }
        if let card = look.children?.old?.swap.card(at: time) {
            let turn = Turn(card), pose = turn.pose(bounds)
            bend = .bend(pose, turn.whole(bounds), before: c.t, bend)
            c.t = pose.then(c.t)
        }
        if isGuarded, !showsGuarded { showsGuarded = c.t.area(bounds).touches(visible) || c.reaches(visible, bounds, bend) }
        let radii = e.kind == .circle ? look.radii(e, frame.size) : shown?.radii.clamped(frame.size) ?? look.radii(e, frame.size)
        let blurs = blur > 0 && !blursItself(e)
        if blurs {
            if bendCapture != .idle, area.touches(visible, within: 3 * blur * c.t.magnitude) {
                bendCapture = .cancelled
                return
            }
        }
        func content(_ c: Canvas, _ visible: Area) {
            if let color = tilt?.color { c.fill(bounds, radii, color) }
            compose(e, look, shown, c, bounds, radii, resting: resting, visible)
        }
        func softened(_ body: () -> Void) {
            guard blurs else { return body() }
            blurDepth += 1
            if look.blend == nil, bend == nil, animations.moves(e) {
                let (id, start) = (ObjectIdentifier(e), stage)
                let isDrawn = restless[id] == nil ? c.softened(blur, bounds, visible, content) : false
                if isDrawn == true {
                    blurDepth -= 1
                    return
                }
                if isDrawn == false { restless[id] = turn }
                rewind(to: start)
            }
            loom_blur_begin()
            body()
            _ = loom_blur_end(Float(blur * c.t.magnitude))
            blurDepth -= 1
        }
        let start = stage
        let turns = !c.t.isEven && (look.blend == nil || !c.t.isStraight) && !(c.t.isUniform && turnsExactly(e, look, shown))
        if look.blend != nil { blends += 1 }
        let id = ObjectIdentifier(e), blendsBefore = blends
        var isRefused = false
        if bend != nil { blends = 0 }
        defer {
            if bend != nil {
                if !isCopying {
                    if isRefused || refused[id]?.blends == blends {
                        refused[id] = (turn, blends)
                    } else if refused.removeValue(forKey: id) != nil {
                        again(1.0 / 60)
                    }
                }
                blends += blendsBefore
            }
        }
        func drawsTurned(_ c: Canvas) -> Bool {
            if let bend, !isRefused, refused[id] == nil {
                let outer = needsWindow, reads = !c.isFlat && c.t.isStraight
                needsWindow = false
                let tilted = c.tilted(visible, bounds, bend) { canvas, visible in
                    content(canvas, visible)
                    return !(reads && needsWindow)
                }
                let staysInPlace = reads && needsWindow, mixes = blends > 0 && !needsWindow && !isCopying
                needsWindow = outer || needsWindow
                if tilted { return true }
                rewind(to: start)
                if staysInPlace { return false }
                (isRefused, blends) = (mixes, 0)
            }
            guard turns else { return false }
            if c.turned(visible, content) { return true }
            rewind(to: start)
            return false
        }
        let fadesView = c.alpha < canvas.alpha * 0.999
        if let blend = look.blend, turns || look.isFractional || canvas.isShifted || tilt?.color != nil || bend != nil || blurs || !leaf || look.draws || !e.style.pathData.isEmpty || fadesView || !Self.mixesFill(e.style) {
            let mixed = c.mixed(e, blend) { canvas in
                glass.capture {
                    softened {
                        if !drawsTurned(canvas) { content(canvas, visible) }
                    }
                }
            }
            if mixed { return }
            rewind(to: start)
        }
        softened {
            if drawsTurned(c) { return }
            if fadesView, !leaf || tilt?.color != nil || shown != nil || look.hasParticleOverlay || look.surface.isSeen || look.hasStateColor || look.draws && ![.text, .image, .media, .svg].contains(e.kind) {
                let faded = c.faded { canvas in
                    glass.capture { content(canvas, visible) }
                }
                if faded { return }
                rewind(to: start)
            }
            content(c, visible)
        }
    }

    private static func scaled(_ scale: Double, _ e: Element, _ frame: CGRect) -> Affine {
        let anchor = e.style.transformAnchor, x = Double(frame.width * anchor.x), y = Double(frame.height * anchor.y)
        return Affine.translation(-x, -y).then(.scale(scale, scale)).then(.translation(x, y))
    }

    private struct Stage {
        let showsGuarded: Bool
        let strips: Int, held: Int, lifted: Int
    }

    private var stage: Stage { Stage(showsGuarded: showsGuarded, strips: strips.count, held: held.count, lifted: lifted.count) }

    private func rewind(to start: Stage) {
        showsGuarded = start.showsGuarded
        if strips.count > start.strips { strips.removeLast(strips.count - start.strips) }
        if held.count > start.held { held.removeLast(held.count - start.held) }
        if lifted.count > start.lifted { lifted.removeLast(lifted.count - start.lifted) }
    }

    private func inside(_ c: Canvas, _ visible: Area, _ bounds: CGRect, clip: Radii? = nil, _ body: (Canvas, Area) -> Void) {
        var c = c
        if c.isBetween {
            let start = stage
            if c.turned(visible, clip: clip.map { (bounds, $0) }, body) { return }
            rewind(to: start)
            c.isBetween = false
        }
        guard let clip else { return body(c, visible) }
        c.clipping(bounds, clip) { body($0, visible) }
    }

    private func compose(_ e: Element, _ look: Look, _ shown: Moving?, _ c: Canvas, _ bounds: CGRect, _ radii: Radii, resting: Affine, _ visible: Area) {
        var c = c
        if look.isFractional || c.isShifted && e.needsLayer { (c.isBetween, c.isShifted) = (!c.isOnGrid(bounds), false) }
        func content() {
            if let mask = shown?.rectMask {
                mask.draw(c, visible: visible) { clipped, region in
                    draw(e, look, shown, clipped, bounds, radii, resting: resting, region)
                }
            } else {
                draw(e, look, shown, c, bounds, radii, resting: resting, visible)
            }
        }
        guard let shadow = shadow(look, shown), !shadow.plan.usesPath, shadow.ink.a > 0 else { return content() }
        let plan = shadow.plan
        c.shaded(dx: Double(plan.offset.width), dy: Double(plan.offset.height), radius: Double(plan.radius), shadow.ink, content)
    }

    private func draw(_ e: Element, _ look: Look, _ shown: Moving?, _ c: Canvas, _ bounds: CGRect, _ radii: Radii, resting: Affine, _ visible: Area) {
        let shades = EffectShade.layers(of: e, look, c, bounds, visible, in: self)
        if !shades.isEmpty, bendCapture != .idle, c.t.area(bounds).touches(visible) {
            bendCapture = .cancelled
            return
        }
        let outside = shaded, visible = shades.last?.visible ?? visible
        if !shades.isEmpty {
            shadow(look, shown)?.paint(c, bounds, boxRadii(e, bounds, radii))
            guard !visible.isEmpty else { return }
            shaded = e
            for shade in shades { shade.begin() }
        }
        defer {
            if !shades.isEmpty {
                shaded = outside
                for shade in shades.reversed() where shade.finish(e, in: self) { again(1.0 / 60) }
            }
        }
        if let masks = keyframeMasks(e, shown, bounds) {
            for mask in masks {
                mask.draw(c, visible: visible) { clipped, region in
                    paint(e, look, shown, clipped, bounds, radii, resting: resting, region)
                }
            }
            return
        }
        if look.holdsBody, let mask = bodyMask(e, bounds) {
            let start = stage
            let isMasked = masked(e, mask, c, bounds, visible) { paint(e, look, shown, c, bounds, radii, resting: resting, visible) }
            guard !isMasked else { return }
            rewind(to: start)
            if look.draws { content(e, look, c, bounds, look.padding, radii, visible, shown, blurred: false) }
            if e.hasChildren { drawChildren(e, look, c.descended, bounds, radii, visible) }
            return
        }
        let hasMask = usesMask && look.hasMask
        if hasMask, let strips = maskStrips(e, c, bounds) {
            spoil()
            if c.t.area(bounds).touches(visible) { again(1.0 / 60) }
            for strip in strips {
                guard strip.area.touches(visible) else { continue }
                c.clipped(to: strip.area) { clipped in
                    var inner = clipped
                    inner.alpha *= strip.alpha
                    paint(e, look, shown, inner, bounds, radii, resting: resting, visible.shared(strip.area))
                }
            }
            return
        }
        if hasMask, let mask = mask(e, bounds, shown?.pathMask) {
            if strokes(mask, e, look, shown, c, bounds, radii) { return }
            if shown == nil, fills(mask, e, look, c, bounds, radii), !mask.isImage { return }
            if !(mask.isImage && fills(mask, e, look, c, bounds, radii)) {
                func body() {
                    let outer = maskOwner
                    maskOwner = e
                    paint(e, look, shown, c, bounds, radii, resting: resting, visible)
                    maskOwner = outer
                }
                let start = stage
                guard !masked(e, mask, c, bounds, visible, body) else { return }
                rewind(to: start)
                return body()
            }
        }
        paint(e, look, shown, c, bounds, radii, resting: resting, visible)
    }

    private func paint(_ e: Element, _ look: Look, _ shown: Moving?, _ c: Canvas, _ bounds: CGRect, _ radii: Radii, resting: Affine, _ visible: Area) {
        let leaf = !e.hasChildren
        var finishSurface: (() -> Void)?
        var blurred = false
        var plainBorder: (width: Double, ink: Ink)?
        func surface() -> Canvas {
            var surface = c
            surface.blend = c.mixing !== e ? look.blend : nil
            return surface
        }
        switch look.surface {
        case _ where shown != nil || look.hasStateColor && (pressLook === e || hoverColored === e): finishSurface = box(e, look, surface(), bounds, radii, shown, resting: resting, in: visible, blurred: &blurred)
        case .none: break
        case let .plain(ink, border, line):
            surface().fill(bounds, radii, ink)
            if border > 0 { plainBorder = (border, line) }
        case let .custom(box?): finishSurface = box.paint(surface(), bounds, radii, palette)
        case .custom: finishSurface = box(e, look, surface(), bounds, radii, resting: resting, in: visible, blurred: &blurred)
        }
        if look.draws {
            let area = shown != nil ? contentBounds(e, bounds) : e.kind == .text ? CGRect(origin: .zero, size: e.layerFrame.size) : bounds, isBlurred = blurred
            inside(c, visible, bounds, clip: Self.contentClip(e, look, radii)) { content(e, look, $0, area, look.padding, radii, $1, shown, blurred: isBlurred) }
        }
        if look.hasParticleOverlay {
            if look.bounded {
                c.clipping(bounds, radii) { particleOverlay(e, $0, bounds) }
            } else {
                particleOverlay(e, c, bounds)
            }
        }
        if !leaf, e.kind != .scene3D {
            var finishGroup: (() -> Void)?
            if look.groups, glass.enabled {
                if look.clips { c.clipping(bounds, radii) { finishGroup = group(e, $0) } } else { finishGroup = group(e, c) }
            }
            let scrolls = e.kind.isScroll
            if e.isPager, e.pagerOffset == 0 { e.pagerKeep = -1 }
            if e.kind == .hscroll {
                strips.append(e.link)
                _ = e.takeRevealAnimation()
            }
            if look.clips, !scrolls, !holdsRaised, !holdsContent, c.isBetween, !usesBlend || !blendPaths[Int(e.node)] {
                inside(c, visible, bounds, clip: radii) { drawChildren(e, look, $0, bounds, radii, $1.shared($0.t.area(bounds))) }
                finishGroup?()
                if let border = plainBorder { c.fill(bounds, radii, nil, border: border.width, borderInk: border.ink) } else { finishSurface?() }
                return
            }
            if look.clips || scrolls {
                let area = c.t.area(bounds)
                let holdsParts = (holdsRaised || holdsContent) && look.clips
                if holdsParts { heldClips.append((c, bounds, radii)) }
                defer { if holdsParts { heldClips.removeLast() } }
                func descend(_ clipped: Canvas, _ area: Area, source: Bool = false) {
                    var inner = clipped
                    inner.isBetween = false
                    let outer = animations.scrolled
                    if scrolls {
                        if animations.enter(e) { again(1.0 / 60) }
                        let slide = animations.scrolled.slide
                        (inner.t, inner.viewport, scrollPlaces) = (clipped.scrolled(e.scrollOffset, slid: slide), c.place, scrollPlaces &* 31 &+ e.scrollPosition.hashValue)
                    }
                    drawChildren(e, look, inner, bounds, radii, source ? area : visible.shared(area))
                    animations.scrolled = outer
                }
                if e.kind == .scroll, look.bendsBottom, !e.isPager, blurDepth == 0,
                   let bend = ScrollBend(bounds.size, c, look.clips ? c.rounding(bounds, radii) : c.clips) {
                    func bent(_ clipped: Canvas) {
                        if !bend.edge.shared(visible).isEmpty {
                            guard bendCapture == .idle else {
                                bendCapture = .cancelled
                                return
                            }
                            var applied = false
                            clipped.clipped(to: bend.edge) { _ in
                                bendCapture = .active
                                loom_bend_begin()
                                var whole = c
                                whole.clips = []
                                whole.clipped(to: bend.source) { descend($0, bend.source, source: true) }
                                applied = bend.finish(cancelled: bendCapture == .cancelled)
                                bendCapture = .idle
                            }
                            guard applied else {
                                descend(clipped, look.clips ? area : visible)
                                return
                            }
                        }
                        if !bend.head.isEmpty, bend.head.touches(visible) {
                            clipped.clipped(to: bend.head) { descend($0, bend.head) }
                        }
                    }
                    if look.clips {
                        c.clipping(bounds, radii, mixes: usesBlend && blendPaths[Int(e.node)]) { bent($0) }
                    } else {
                        bent(c)
                    }
                } else if look.clips {
                    c.clipping(bounds, radii, mixes: usesBlend && blendPaths[Int(e.node)]) { descend($0, area) }
                } else {
                    descend(c, visible)
                }
                finishGroup?()
                if let border = plainBorder { c.fill(bounds, radii, nil, border: border.width, borderInk: border.ink) } else { finishSurface?() }
                if scrolls { scroller(e, c) }
                return
            }
            drawChildren(e, look, c.descended, bounds, radii, visible)
            finishGroup?()
        }
        if let border = plainBorder { c.fill(bounds, radii, nil, border: border.width, borderInk: border.ink) } else { finishSurface?() }
    }

    private func particleOverlay(_ e: Element, _ c: Canvas, _ bounds: CGRect) {
        let id = ObjectIdentifier(e), overlay = particleOverlays[id].flatMap { $0.owner === e ? $0 : nil } ?? ParticleOverlay(e)
        (particleOverlays[id], overlay.turn) = (overlay, turn)
        guard case let .record(fields) = e.style.particles, fields["style"]?.text == "spoiler" else {
            overlay.dust = nil
            let emitter = overlay.particles ?? Particles()
            overlay.particles = emitter
            return particles(e, c, bounds, emitter)
        }
        let dust = overlay.dust ?? MediaDust()
        (overlay.particles, overlay.dust) = (nil, dust)
        let opacity = dust.update(revealed: fields["revealed"]?.isTruthy == true, at: time)
        if dust.fading { again(1.0 / 60) }
        guard opacity > 0 else { return }
        let stationary = fields["stationary"]?.isTruthy == true, holes = stationary ? [] : dustHoles(e)
        scatter { [dustLimit] now in
            var specks = Specks(c, Ink(1, 1, 1).faded(opacity), within: Area(MediaDustLayout(bounds, moving: !stationary).frame))
            dust.draw(bounds, stationary: stationary, time: now, limit: dustLimit, holes: holes) { specks.add(x: $0, y: $1, side: $2, $3) }
            specks.paint()
        }
    }

    private func dustHoles(_ e: Element) -> [MediaDust.Hole] {
        var holes: [MediaDust.Hole] = []
        func collect(_ parent: Element) {
            for (child, look) in shownChildren(parent) {
                if child.kind.isTransparent {
                    collect(child)
                } else if !isUnseen(child) {
                    let shown = animated(child)
                    if look.oneSided, (shown?.turn ?? Turn(child)).facesAway { continue }
                    let frame = shown?.frame ?? child.layerFrame
                    let rect = pose(child, shown?.turn, frame).bounds(CGRect(origin: .zero, size: frame.size))
                    let radius = shown?.radii.clamped(frame.size) ?? look.radii(child, frame.size)
                    holes.append(MediaDust.Hole(rect: rect, radii: radius))
                }
            }
        }
        collect(e)
        return holes
    }

    private func ripple(_ e: Element, _ c: Canvas, _ bounds: CGRect, _ radii: Radii) {
        guard let color = e.style.ripple else { return }
        for wave in ripples.current(e) {
            guard let ink = palette.ink(color), ink.a > 0 else { return }
            c.circle(wave.center, wave.radius(at: time), in: bounds, radii, ink.faded(wave.opacity(at: time)))
            if wave.isMoving(at: time) { again(1.0 / 60) }
        }
    }

    private func plate(_ reorder: Reorder) -> RowDrag.Plate<Ink>? {
        reorder.plate(otherwise: palette.ink(.token("background"), "background")) { palette.ink($0) }
    }

    private func card(_ reorder: Reorder) -> (rect: CGRect, radii: Radii)? {
        guard let card = reorder.roundedCard, let back = Self.content(reorder.container, bodies, scrollPaths).inverse else { return nil }
        return (Self.window(card, bodies, scrollPaths).then(back).bounds(CGRect(origin: .zero, size: card.frame.size)), Radii(card.style, card.frame.size))
    }

    private func gap(_ reorder: Reorder, _ canvas: Canvas) {
        if reorder.isMoving(at: time) { again(0) }
        guard let ink = plate(reorder)?.gap?.color else { return }
        let shift = reorder.gapSlide(at: time), slot = reorder.slot.offsetBy(dx: shift.x, dy: shift.y)
        guard let card = card(reorder) else { return canvas.fill(slot, ink) }
        canvas.clipping(card.rect, card.radii) { $0.fill(slot, ink) }
    }

    private func liftRow() {
        guard let reorder, var canvas = liftedCanvas else { return }
        liftedCanvas = nil
        let slot = reorder.slot, at = reorder.position(at: time), plate = plate(reorder), corners = reorder.cornersSlide(at: time)
        canvas.clips = []
        canvas.t = Affine.translation(Double(at.x - slot.minX), Double(at.y - slot.minY)).then(canvas.t)
        func body(_ canvas: Canvas) {
            if let plate { canvas.fill(slot, plate.color) }
            hidesDividers = true
            drawChildren(reorder.row, canvas, Area(window))
            hidesDividers = false
        }
        canvas.clipping(slot, Radii()) { inner in
            guard plate != nil, let card = card(reorder) else { return body(inner) }
            inner.clipping(card.rect.offsetBy(dx: corners.x, dy: corners.y), card.radii, body)
        }
    }

    private func rest(of e: Element) -> Animations.Rest {
        Animations.Rest(frame: e.layerFrame, stamp: e.styleStamp, palette: type.generation, pressed: pressLook === e, hovered: hoverColored === e, rightToLeft: e.rightToLeft, mirrored: e.mirroredInParent)
    }

    func stands(_ e: Element) -> Bool {
        animations.leaves(e) || animations.covers(e) && (isFixture && e.style.scrub == nil || animations.rests(animations.known(e), rest(of: e)))
    }

    func cycles(_ e: Element) -> Bool { animations.cycles(e, rest(of: e)) }

    func animated(_ e: Element) -> Moving? { animated(e, deferringWake: false).look }

    private func animated(_ e: Element, deferringWake: Bool) -> (look: Moving?, wakeUnlessCulled: Double?) {
        animations.follow(e)
        guard animations.covers(e), !isFixture || e.style.scrub != nil else { return (nil, nil) }
        let rest = rest(of: e), known = animations.known(e)
        if animations.rests(known, rest) { return (nil, nil) }
        let shown = animations.shown(e, known, rest, palette: palette, reduced: reducesMotion) { model(e) }
        guard shown.running || e.style.scrub != nil || shown.look.revealMask != nil || shown.look.rectMask != nil || shown.look.reveal != nil else {
            animations.settle(e, rest)
            return (nil, nil)
        }
        animations.play(e, rest, opacity: shown.look.opacity)
        if shown.running, animations.moves(e) { moves = true }
        if shown.running, !animations.stands(e), !animations.isPaused(e) {
            let wake = max(1.0 / 60, animations.pause(of: e) ?? 0)
            if deferringWake, animations.canSleepWhenCulled(e) || animations.turnsInPlace(e) { return (shown.look, wake) }
            again(wake)
        }
        return (shown.look, nil)
    }

    func shown(_ e: Element) -> (look: Shown, running: Bool) {
        let shown = animations.shown(e, animations.known(e), rest(of: e), palette: palette, reduced: reducesMotion) { model(e) }
        return (shown.look.shown, shown.running)
    }

    private func model(_ e: Element) -> Shown {
        let s = e.style
        return Shown(frame: e.layerFrame, opacity: Look.opacity(e), turn: Turn(e), radii: Radii(s, e.layerFrame.size), fill: fill(e), border: Double(s.borderWidth),
                     edge: Tone(color: s.borderColor, ink: s.borderWidth > 0 ? palette.ink(s.borderColor, "separator") : nil), shadow: LoomShadowPlan(s))
    }

    func follow(_ session: LoomLayoutSession) {
        followed = session
        animations.holdsStill = { [weak session] in session?.holdsRowContent($0) == true || session?.holdsRowMotion($0) == true }
        session.runtime.willChange = { [weak self] in self?.record($0) }
        session.onCarriedRows = { [transitions] in transitions.carry($0, by: $1) }
        session.onAnimatedUpdate = { [weak self] update in
            guard let self else { return }
            var parent: Element?, isParentShown = true
            for place in update.places where isOwnShown(place.element) {
                let above = place.element.parent
                if above !== parent { (parent, isParentShown) = (above, areShown(from: above)) }
                if isParentShown { animations.leave(place.element, place.element.layerFrame(in: place.frame)) }
            }
            for scroll in update.scrolls { animations.shift(scroll.element, carried: scroll.carried, slid: scroll.slid) }
            animations.lend(update.curve, onlyMoves: update.onlyMoves)
            moveRows(update)
        }
    }

    private func moveRows(_ update: LoomAnimatedUpdate) {
        let duration = update.curve.delay + update.curve.duration
        if !update.lifted.isEmpty, moveBackdrop != nil { rowMoves.lift(update.lifted, duration: duration) }
        guard !update.fades.isEmpty, reorder == nil else { return }
        for part in update.fades.flatMap({ $0.leaving.map(\.element) + $0.coming }) { animations.forget(part) }
        rowMoves.fade(update.fades, along: update.curve)
    }

    private func wasShown(_ e: Element) -> Bool {
        isOwnShown(e) && areShown(from: e.parent)
    }

    private func isOwnShown(_ e: Element) -> Bool { e.renderObject.map { ($0 as? Look)?.hidden != true } ?? false }

    private func areShown(from e: Element?) -> Bool {
        var node = e
        while let above = node {
            if (above.renderObject as? Look)?.hidden == true { return false }
            node = above.parent
        }
        return true
    }

    private func record(_ e: Element) {
        if !e.kind.isTransparent, wasShown(e) { animations.record(e, model(e)) }
    }

    private static func contentClip(_ e: Element, _ look: Look, _ radii: Radii) -> Radii? {
        guard look.clips else { return nil }
        switch e.kind {
        case .image, .media, .colorPicker, .scene3D, .textField, .searchField, .tokenField: return nil
        default: return clipRadii(e, look, radii)
        }
    }

    private static func clipRadii(_ e: Element, _ look: Look, _ radii: Radii) -> Radii {
        look.shadow == nil && (e.roundsLayer || !e.style.corners.isNull) ? radii : Radii()
    }

    static func inner(_ bounds: CGRect, _ padding: Insets) -> CGRect {
        CGRect(x: bounds.minX + padding.leading, y: bounds.minY + padding.top, width: max(0, bounds.width - padding.horizontal), height: max(0, bounds.height - padding.top - padding.bottom))
    }

    func contentBounds(_ e: Element, _ bounds: CGRect) -> CGRect {
        switch e.kind {
        case .image, .svg, .media, .divider, .progress: return bounds
        case .text:
            let x = e.style.textAlign == .center ? (bounds.width - e.frame.width) / 2 : e.style.textAlign == .end ? bounds.width - e.frame.width : 0
            return CGRect(x: x, y: (bounds.height - e.frame.height) / 2, width: e.frame.width, height: e.frame.height)
        default: return CGRect(origin: .zero, size: e.layerFrame.size)
        }
    }

    func ink(_ e: Element) -> Ink? { fill(e).ink }

    private func fill(_ e: Element) -> Tone {
        let s = e.style
        if s.pathData.isEmpty, pressLook === e, let press = s.pressColor { return Tone(color: press, ink: palette.ink(press, "highlight"), state: true) }
        if s.pathData.isEmpty, hoverColored === e, !s.disabled, let hover = s.hoverColor, let ink = palette.ink(hover) { return Tone(color: hover, ink: ink, state: true) }
        switch e.kind {
        case .circle, .rect: return Tone(color: s.background ?? s.foreground, ink: palette.ink(s.background ?? s.foreground))
        case .textField: return nativeControls.contains(.textField) ? Tone() : Tone(color: s.background, ink: palette.ink(s.background, "surface"))
        case .searchField: return Tone(color: s.background, ink: palette.ink(s.background, "searchField"))
        case .divider, .slider, .progress, .toggle, .segments, .stepSlider, .radialProgress: return Tone()
        default: return Tone(color: s.background, ink: palette.ink(s.background))
        }
    }

    private func shadow(_ look: Look, _ shown: Moving?) -> BoxShadow? {
        guard let shown else { return look.shadow }
        return BoxShadow(shown.shadow, palette, opacity: shown.shadowOpacity)
    }

    private func boxRadii(_ e: Element, _ bounds: CGRect, _ radii: Radii) -> Radii {
        guard radii.isZero else { return radii }
        switch e.kind {
        case .textField: return Radii(6).clamped(bounds.size)
        case .searchField: return Radii(Double(bounds.height) / 2)
        default: return radii
        }
    }

    private func box(_ e: Element, _ resolved: Look, _ c: Canvas, _ bounds: CGRect, _ radii: Radii, _ shown: Moving? = nil, resting: Affine, in visible: Area, blurred: inout Bool) -> (() -> Void)? {
        let s = e.style
        if e.kind == .searchField, s.stripWheel { return nil }
        let radii = boxRadii(e, bounds, radii)
        defer { ripple(e, c, bounds, radii) }
        if shaded !== e { shadow(resolved, shown)?.paint(c, bounds, radii) }
        let look = glass.enabled && glassSegments(e) == nil ? glassLook(e) : nil
        if !s.pathData.isEmpty {
            if look == nil { flatOutline(e, c, bounds, frame: shown?.pathFrame) }
            path(e, resolved, c, bounds, shown)
            if let look {
                return single(e, look, c, resting, bounds, corner: shown?.radii.tl, frame: shown?.pathFrame) {
                    flatOutline(e, c, bounds, frame: shown?.pathFrame)
                }
            }
            return nil
        }
        let stencil = e === maskOwner ? nil : imageMask(s.mask.fields)
        let hasStencil = stencil?.isImage == true
        let shader = e.kind == .rect && !hasStencil ? ShaderFill(s.shader) : nil
        let spaced = spaceInks != nil && s.gradient.fields?["space"]?.asString?.isEmpty == false
        let gradient = shader != nil ? nil : spaced ? spacedGradient(e, s.gradient, bounds, on: c) : Self.gradient(s.gradient, bounds, palette, shown: shown)
        #if LOOM_ANDROID_DEMO
        if let gradient, let tint = gradient.stops.first?.ink, gradient.stops.allSatisfy({ $0.ink == tint }),
           let parent = e.parent, parent.style.mask.asString == "content", parent.children.count == 2,
           let mask = parent.children.first(where: { $0.style.maskContent }) {
            var names = Set<String>()
            mask.forEachDescendant { child in
                if !child.style.hidden, !child.style.image.isEmpty { names.insert(child.style.image) }
            }
            if names.count == 1, let name = names.first, case let .vector(vector, _)? = images.art(name) {
                c.vector(vector, bounds, current: tint, tint: tint)
                return nil
            }
        }
        #endif
        let wallpaper = shader == nil && look == nil ? Wallpaper(s.gradient, palette, maxDuration: limits.duration) : nil
        let shimmer = shader == nil && look == nil ? Shimmer(s.gradient, palette, bounds.size) : nil
        let filled = gradient == nil && shader == nil && wallpaper == nil
        var ink = filled && !spaced ? (shown?.fill ?? fill(e)).ink : nil
        if let under = liftedBackdrop(e), (ink?.a ?? 0) < 1 {
            c.fill(bounds, radii, under)
            ink = nil
            again(1.0 / 60)
        }
        let backdrop = e.kind == .segments ? e.glassBackdrop : s.desktopBackdrop, isFlat = look == nil && !(e.kind == .segments && glassSegments(e) != nil), baked = isFlat && GlassLook.isBaked(backdrop) && !GlassSetting.reducesTransparency
        if baked {
            if let ink, !hasStencil { c.fill(bounds, radii, ink) }
            BakedGlass(backdrop, palette, corner: Double(s.cornerRadius), size: bounds.size).paint(c, bounds)
        } else if !s.backdrop.isNull, isFlat {
            blurred = Backdrop(s.backdrop, palette, blurLimit: limits.blur).map { backdrop in
                if c.isFlat, c.place.isStraight, backdrop.isBlurred { needsWindow = true }
                return c.backdrop(backdrop, bounds, radii)
            } ?? false
            if !blurred, !backdrop.isNull { surface(backdrop, c, bounds, radii) }
        }
        if let ink, case let .image(id, size, mode)? = stencil {
            self.stencil(id, size, mode, c, bounds, ink)
            return nil
        }
        if let shader, fill(shader, e, c, bounds, radii, in: visible) { again(1.0 / 60) }
        var finishGlass: (() -> Void)?
        if let look {
            finishGlass = glassFill(e, look, c, resting, bounds, radii, shown, ink, gradient: gradient)
        } else if let wallpaper {
            if c.isFlat, c.place.isStraight, wallpaper.pattern?.blends == true { needsWindow = true }
            paint(wallpaper, e, c, bounds, radii)
        } else if let shimmer {
            spoil()
            resolved.pause.follow(animations.pausesLoops(e), at: time)
            let now = resolved.pause.time(at: time - animations.lag), isLit = !isFixture
            let moves = isLit && !resolved.pause.isPaused && !c.t.area(bounds).shared(visible).isEmpty && !RenderWindows.current.isOccluded
            play { elapsed in
                shimmer.paint(c, bounds, radii, at: isLit ? now + elapsed : nil)
                return moves ? shimmer.nextFrame(at: now + elapsed) : nil
            }
        } else {
            c.fill(bounds, radii, baked ? nil : ink, gradient: gradient)
        }
        if e.kind == .rect, shader == nil, fillInstances(e, c, bounds, radii, in: visible) { again(1.0 / 60) }
        guard let edge = BoxEdge(e, shown) else { return finishGlass }
        let line = shown?.edge.ink ?? palette.ink(s.borderColor, "separator")
        return { [finishGlass] in
            finishGlass?()
            edge.paint(c, bounds, radii, line)
        }
    }

    var moveBackdrop: Ink? { palette.ink(followed?.hostRules.moveBackdrop.map(ColorRef.token)) }

    private func liftedBackdrop(_ e: Element) -> Ink? { rowMoves.isLifted(e) && animations.slides(e) ? moveBackdrop : nil }

    private static func mixesFill(_ style: ElementStyle) -> Bool {
        guard style.shader.isNull else { return false }
        guard let fields = style.gradient.fields else { return true }
        let type = fields["type"]?.asString
        return type != "radial" && type != "conic" && (fields["colors"]?.asList?.count ?? 0) <= 16
    }

    private func spacedGradient(_ e: Element, _ value: Value, _ bounds: CGRect, on c: Canvas) -> Gradient? {
        let inks = spaceInks?(e, value, CGFloat(c.t.area(bounds).top), bounds.height) ?? []
        let last = Double(max(1, inks.count - 1))
        let stops = inks.enumerated().map { (at: Double($0.offset) / last, ink: $0.element) }
        return Self.linear(CGPoint(x: bounds.width / 2, y: 0), CGPoint(x: bounds.width / 2, y: bounds.height), stops, bounds.size)
    }

    static func gradient(_ value: Value, _ bounds: CGRect, _ palette: Palette, shown: Moving? = nil) -> Gradient? {
        guard case let .record(g) = value, case let .list(items)? = g["colors"], !items.isEmpty else { return nil }
        let plan = LoomGradientPlan(g, colorCount: items.count)
        let rawInks = shown?.gradientColors ?? items.map { palette.ink(ColorRef($0), "clear") }
        let ordered = LoomGradientPlan.orderedStops(stops: shown?.gradientStops ?? plan.locations, colors: rawInks)
        let places = ordered.stops
        #if !LOOM_ANDROID_DEMO
        let inks = ordered.colors
        if plan.kind == .conic {
            let angle = shown?.gradientAngle.map(LoomGradientPlan.normalizedConicAngle) ?? plan.conicAngle
            return Gradient(stops: zip(places, inks).map { ($0, $1) }, angle: angle, conic: plan.startPoint)
        }
        #else
        var inks = ordered.colors
        for i in inks.indices where inks.count > 2 && inks[i].a == 0 && plan.kind != .radial {
            let near = inks.indices.contains(i - 1) && inks[i - 1].a > 0 ? inks[i - 1] : inks.indices.contains(i + 1) ? inks[i + 1] : inks[i]
            inks[i] = near.opaque(0)
        }
        #endif
        let w = Double(bounds.width), h = Double(bounds.height)
        let from = CGPoint(x: Double(plan.startPoint.x) * w, y: Double(plan.startPoint.y) * h)
        let to = CGPoint(x: Double(plan.endPoint.x) * w, y: Double(plan.endPoint.y) * h)
        if plan.kind == .radial {
            return Gradient(stops: zip(places, inks).map { ($0, $1) }, angle: 0, radial: (from, CGSize(width: abs(to.x - from.x), height: abs(to.y - from.y))))
        }
        return linear(from, stretched(from, to, bounds.size), zip(places, inks).map { ($0, $1) }, bounds.size)
    }

    static func stretched(_ from: CGPoint, _ to: CGPoint, _ size: CGSize) -> CGPoint {
        let w = Double(size.width), h = Double(size.height)
        guard w > 0, h > 0 else { return to }
        let x = Double(to.x - from.x) / w, y = Double(to.y - from.y) / h, length = x * x + y * y
        guard length > 0 else { return to }
        let dx = x / w / length, dy = y / h / length, reach = dx * dx + dy * dy
        return CGPoint(x: Double(from.x) + dx / reach, y: Double(from.y) + dy / reach)
    }

    static func linear(_ from: CGPoint, _ to: CGPoint, _ stops: [(at: Double, ink: Ink)], _ size: CGSize) -> Gradient? {
        guard let last = stops.last?.ink else { return nil }
        let w = Double(size.width), h = Double(size.height)
        let dx = Double(to.x - from.x), dy = Double(to.y - from.y), length = hypot(dx, dy)
        guard length > 0 else { return Gradient(stops: [(0, last), (1, last)], angle: 180) }
        let ux = dx / length, uy = dy / length, span = max(0.001, abs(ux) * w + abs(uy) * h)
        let offset = Double(from.x) * ux + Double(from.y) * uy - (w / 2 * ux + h / 2 * uy - span / 2)
        return Gradient(stops: stops.map { ((offset + $0.at * length) / span, $0.ink) }, angle: atan2(dy, dx) * 180 / .pi + 90)
    }

    func outline(_ e: Element, _ c: Canvas, _ bounds: CGRect, frame: PathFrame? = nil) -> (VectorContent, VectorNode, Canvas)? {
        let s = e.style, look = self.look(e)
        if look.outline == nil { look.outline = images.path(s.pathData) }
        guard let shape = look.outline else { return nil }
        var inner = c
        if s.contentMode != "original" { inner.t = PathFrame.fit(shape.box, in: bounds.size).then(c.t) }
        return (frame?.content ?? shape.content, frame?.node ?? shape.node, inner)
    }

    private func path(_ e: Element, _ resolved: Look, _ c: Canvas, _ bounds: CGRect, _ shown: Moving?) {
        let s = e.style
        let traced = shown == nil ? resolved.traced.flatMap { $0.fits(c.t, bounds.size) ? $0 : nil } : nil
        var next = TracedPath(t: c.t, size: bounds.size)
        lazy var shape = outline(e, c, bounds, frame: shown?.pathFrame)
        defer { resolved.traced = shown == nil ? next : nil }
        if let ink = shown?.fill.ink ?? palette.ink(s.background ?? s.foreground) {
            let color = ink.faded(c.alpha).packed
            next.fill = TracedPath.draw(traced?.fill, color) {
                guard let (vector, node, inner) = shape else { return }
                inner.trace(vector, node)
                loom_path_fill(color, s.fillRule == "evenOdd")
            }
        }
        let border = shown?.border ?? Double(s.borderWidth)
        guard border > 0 else { return }
        let color = (shown?.edge.ink ?? palette.ink(s.borderColor, "separator")).faded(c.alpha).packed
        next.stroke = TracedPath.draw(traced?.stroke, color) {
            guard let (vector, node, inner) = shape else { return }
            let dash = LoomStrokeDash(s.dash).map { LoomStrokeDash(pattern: $0.pattern, phase: shown?.dashPhase ?? $0.phase) }
            inner.traceStroke(vector, node, trim: shown?.pathStroke ?? StrokeTrim(s.stroke), dash: dash, unit: c.t.magnitude)
            loom_path_stroke(color, Float(border * c.t.magnitude), UInt32(LoomStrokeCap(named: s.lineCap).rawValue), UInt32(LoomStrokeJoin(named: s.lineJoin).rawValue))
        }
    }

    func isHosted(_ e: Element) -> Bool {
        (nativeControls.contains(e.kind) || e.kind == .searchField || e.kind == .tokenField) && e.kind != .media && hostsContent?(e) == true
    }

    private func content(_ e: Element, _ look: Look, _ c: Canvas, _ bounds: CGRect, _ padding: Insets, _ radii: Radii, _ visible: Area, _ shown: Moving?, blurred: Bool) {
        if isHosted(e) { return }
        let s = e.style
        let inner = Self.inner(CGRect(origin: .zero, size: bounds.size), padding)
        switch e.kind {
        case .text:
            if oldSide(e) != nil, let old = look.changes?.swap?.old { return draw(old.placed, e, c) }
            defer { paintFound(e, c) }
            guard let letters = shown?.letters else { return text(e, look, c, inner, bounds.size, visible) }
            draw(letters, e, ink: s.counter.isEmpty ? state(of: e)?.tint : nil, c, inner)
        case .image:
            let imageRadii = s.clip || (LoomImagePlacement(s.contentMode) ?? .fit).clips ? radii : Radii()
            asking(e, look, shown: bounds.size) { picture(e, look, c, inner, imageRadii, blur: blur(of: e, look, shown)) }
            flights?.cover(e, c, inner, imageRadii, in: self)
            if !s.checkmark.isEmpty { checkmark(e, look, c, inner, turn: turn) }
        case .svg:
            if let vector = s.vector {
                let stroke = VectorStroke(LoomStrokeOverride(s), trim: shown?.pathStroke, dashPhase: shown?.dashPhase, lineWidth: shown?.strokeWidth, unit: c.t.magnitude)
                c.vector(vector, inner, current: palette.ink(foreground(e), "text"), tint: palette.ink(s.tint), stroke: stroke, clipToFrame: true)
            }
        case .media:
            if let parts = layers[ObjectIdentifier(e)]?.parts ?? dusts[Self.source(e)].map({ [$0] }), !parts.isEmpty {
                func draw(_ c: Canvas) { self.draw(parts, of: e, c, at: bounds.origin, visible) }
                return e.style.clip ? c.clipping(bounds, radii, draw) : draw(c)
            }
            asking(e, look, shown: bounds.size) { media(e, c, inner, radii, visible) }
        case .divider: divider(e, c, inner, shown?.dividerInk)
        case .toggle: toggle(e, look, c, inner)
        case .segments: if !drawGlassSegments(e, c) { segments(e, c, blurred: blurred) }
        case .slider where LoomSeekBar.isLinear(e): linear(e, look, c, bounds, visible)
        case .slider: slider(e, c, e.style.vertical ? bounds : inner)
        case .stepSlider: steps(e, c)
        case .progress: progress(e, c, inner)
        case .spinner: spinnerFins(e, &look.pause, c, inner, palette.ink(DesktopSpinner.colorRef(e), "text"))
        case .infiniteProgress: infinite(e, c, bounds, visible)
        case .radialProgress: radial(e, c, bounds, visible)
        case .pieChart: pieChart(e, c, bounds)
        case .fireTimer: fireTimer(e, c, bounds, visible, sendsEvents: !drawsGone && !isBetweenFrames)
        case .textField, .searchField: input(e, c, bounds)
        case .tokenField:
            tokens(e, look, c, bounds) { input(e, $0, bounds) }
            scroller(e, c)
        case .codeField: code(e, c)
        case .colorPicker: ColorPicker.of(e).paint(c, bounds, clip: s.clip ? Self.clipRadii(e, look, radii) : nil)
        case .chart: chart(e, c, bounds)
        case .chartPreview: chartPreview(e, c, bounds)
        case .chartLegend: chartLegend(e, c, bounds)
        case .particles: particles(e, c, bounds, Particles.of(e), visible)
        case .voiceBlob: voiceBlob(e, c, bounds, visible)
        case .timePicker: timePicker(e, c)
        case .glassWave: if glassWave(e, c, bounds) { again(1.0 / 60) }
        case .scene3D:
            if let scene { scene(e, c, bounds, s.clip ? radii : Radii(), visible) } else { Log.note("no drawing for \(e.kind)") }
        default: break
        }
        if look.isGame, game?(e, c, bounds, visible) == false { again(0) }
    }

    private func particles(_ e: Element, _ c: Canvas, _ bounds: CGRect, _ particles: Particles, _ visible: Area = .everywhere) {
        let seen = !reducesMotion && !c.t.area(bounds).shared(visible).isEmpty
        if particles.update(e, palette, time, in: bounds.size, limit: dustLimit, limits: limits, active: active || glass.keyWindow(), seen: seen, turn: turn) {
            let next = particles.next { $0.isEmpty ? nil : images.size($0) }
            if next.extent.map({ c.t.area($0).shared(visible).isEmpty }) != true { pace(next.frame) }
        }
        if particles.isSprite {
            guard seen else { return }
            c.clipping(bounds, Radii()) { drawParticles(e, $0, particles) }
        } else {
            drawParticles(e, c, particles)
        }
    }

    private func draw(_ parts: [LayerPart], of e: Element, _ c: Canvas, at origin: CGPoint, _ visible: Area) {
        for part in parts {
            if part.dust != nil || part.document != nil { spoil() }
            let time = time, window = window, paint = { _ = part.draw(on: c, at: origin, in: window, time: time) { _, _, _ in } }
            if let first = part.blink {
                blink(first.lowerBound - mediaOffset ..< first.upperBound - mediaOffset, paint)
            } else if let step = part.step {
                if refused({ elapsed in
                    let wait = step(elapsed)
                    paint()
                    return wait
                }) != nil { _ = step(-1) }
            } else if part.draw(on: c, at: origin, in: window, time: time, embed: { _ = embed?($0, e, $1, $2, Radii(), $1.t.area($2).shared(visible)) }) { again(Dust.frame) }
        }
    }

    private func drawParticles(_ e: Element, _ c: Canvas, _ particles: Particles) {
        let blend = particles.additive ? Blend("plusL") : nil
        var remainingPixels = dustLimit == nil ? 8_388_608.0 : 1_048_576.0
        for (cell, range) in particles.ranges.enumerated() where !range.isEmpty {
            let name = particles.names[cell], side = CGSize(width: particles.sides[cell], height: particles.sides[cell])
            let art = name.isEmpty ? nil : images.art(name), base = name.isEmpty || particles.isSprite ? side : images.size(name) ?? side
            for spark in particles.sparks[range] {
                let size = CGSize(width: base.width * spark.scale, height: base.height * spark.scale)
                let rect = CGRect(x: spark.x - size.width / 2, y: spark.y - size.height / 2, width: size.width, height: size.height)
                if particles.isSprite {
                    let pixels = size.width * size.height * pow(c.t.magnitude * c.scale, 2)
                    guard pixels.isFinite, pixels <= remainingPixels else { continue }
                    remainingPixels -= pixels
                }
                guard let art else {
                    var dot = c
                    if let blend { dot.blend = blend }
                    dot.fill(rect, Radii(Double(min(size.width, size.height)) / 2), spark.ink)
                    continue
                }
                let ink = spark.ink.opaque(1), tint = particles.tinted[cell] ? ink : nil
                func paint(_ canvas: Canvas) {
                    var rotated = canvas
                    rotated.alpha *= spark.ink.a
                    rotated.t = Affine.translation(-spark.x, -spark.y).then(.rotation(spark.turn)).then(.translation(spark.x, spark.y)).then(canvas.t)
                    switch art {
                    case let .vector(vector, icon):
                        rotated.vector(vector, rect, current: ink, tint: tint ?? icon.tint.map { palette.ink($0, "text") })
                    case let .bitmap(id, _):
                        func image(_ c: Canvas) { _ = c.image(id, rect, picture: rect, Radii(), time: time, tint: tint) }
                        if spark.turn != 0, particles.isSprite ? rotated.turned(rotated.t.area(rect), { c, _ in image(c) }) : spins(id, tint, spark, base, on: canvas) { return }
                        image(canvas.opaque(rotated.alpha))
                    }
                }
                if let blend, c.mixed(e, blend, { paint($0); return true }) { continue }
                paint(c)
            }
        }
    }

    private func spins(_ id: UInt32, _ tint: Ink?, _ spark: Spark, _ size: CGSize, on c: Canvas) -> Bool {
        let bounds = CGRect(x: -size.width / 2, y: -size.height / 2, width: size.width, height: size.height)
        let detail = c.t.magnitude * exp2(log2(max(spark.scale, 1.0 / 16)).rounded(.up))
        guard turnedSparks.takes(id, tint, detail, size, scale: detail * scale) else { return false }
        var turned = c
        turned.alpha *= spark.ink.a
        turned.t = Affine.scale(spark.scale, spark.scale).then(.rotation(spark.turn)).then(.translation(spark.x, spark.y)).then(c.t)
        return turned.turned(turned.t.area(bounds), scale: detail) { canvas, _ in _ = canvas.image(id, bounds, picture: bounds, Radii(), time: time, tint: tint) }
    }

    func selectionInk(of e: Element) -> Ink {
        glass.keyWindow() ? selectionInk?(e) ?? palette.colors["selection"] ?? palette.ink(.token("accent"), "accent").faded(0.3) : Ink(rgb: 0xaaaaaa)
    }

    private func drawSelection(_ e: Element, _ c: Canvas) {
        guard let selection, selection.element === e else { return }
        let ink = selectionInk(of: e)
        let rects = type.selectable(e).selectionRects(selection.range)
        if let height = rects.map(\.height).min() { c.fill(selection: rects, radius: Double(LoomSelectionShapeModel.radius(lineHeight: height)), ink) }
    }

    private func text(_ e: Element, _ look: Look, _ c: Canvas, _ inner: CGRect, _ view: CGSize, _ visible: Area) {
        #if LOOM_PORTABLE
        if let scene = inkScene, !e.style.id.isEmpty, let label = scene.labels[e.style.id] {
            let color = scene.theme.color(e.effectiveForeground, default: "text")
            guard let layout = label.replacingForeground(color).layout(width: .greatestFiniteMagnitude) else { return }
            let text = HostedText(layout, generation: 0, palette: palette)
            return draw(text, at: .zero, ink: palette.ink(e.effectiveForeground, "text"), c)
        }
        #endif
        if let hosted = look.changes?.hosted(turn: turn) ?? type.hosted(e) {
            let placed = placed(hosted, e, inner, view), cut = placed.cut
            c.cut(to: cut) { c in
                drawSelection(e, c)
                guard let morph = look.changes?.hostedMorph else { return draw(hosted, e, look, c, at: placed.origin, visible) }
                c.clipping(CGRect(origin: .zero, size: view), Radii()) { draw(morph, at: placed.origin, $0, visible) }
                contentSteps += 1
                again(1.0 / 60)
            }
            return c.cut(to: LoomTextOutset.emojiCut(cut, of: e)) { drawEmoji(of: placed, e, $0) }
        }
        let s = e.style, placed = placed(e, look, inner, view)
        if selection != nil { c.cut(to: placed.cut) { drawSelection(e, $0) } }
        shownEmoji = emoji(in: placed, of: e)
        defer { shownEmoji = nil }
        if let path = look.path {
            let run = look.pathText ?? TextAlongPath()
            look.pathText = run
            if run.draw(placed, along: path, in: CGRect(origin: .zero, size: e.frame.size), c, visible, at: animations.clock(e, at: time + animations.lag), lag: animations.lag,
                        turn: turn, moves: active && !isFixture && !reducesMotion) {
                if run.isMoving, !animations.stands(e) { again(1.0 / 60) }
                return
            }
        }
        if !s.roll.isNull || look.roll != nil, rolls(placed, e, look, c) { return }
        if physicsLetters?(e, placed, c, visible) == true { return }
        guard let shown = look.changes else { return draw(placed, e, c) }
        if !s.counter.isEmpty { follow(placed, e, shown) }
        if let roll = shown.roll, s.glyphRange.isNull {
            c.backgrounds(of: placed)
            for glyph in roll.glyphs(at: time) where glyph.pose.opacity > 0 { draw(glyph, of: placed, c, in: shown) }
        } else if let morph = shown.morph {
            for step in morph.letters.steps(at: time) {
                let shown = step.isNew ? placed : morph.old, splits = shown.drawsLetters
                draw(step, of: step.isNew ? morph.letters.new : morph.letters.old, byLines: !splits, c, visible) { c, letter in
                    if splits { c.textPiece(type.piece(letter, of: shown.block), of: shown) } else { draw(shown, e, c, lines: shown.block.lines(around: letter.bytes)) }
                }
            }
        } else if let stream = shown.stream {
            draw(stream, placed, e, shown.frame, c)
        } else {
            return draw(placed, e, c)
        }
        contentSteps += 1
        again(1.0 / 60)
    }

    private func placed(_ hosted: HostedText, _ e: Element, _ inner: CGRect, _ view: CGSize) -> HostedText.Placed {
        HostedText.Placed(hosted: hosted, origin: HostedText.origin(of: hosted.size, e, in: inner), view: view)
    }

    private func placed(_ e: Element, _ look: Look, _ inner: CGRect, _ view: CGSize) -> Typesetter.Placed {
        let s = e.style, text = look.text(e, type, width: inner.width, ink: s.counter.isEmpty ? state(of: e)?.tint : nil, isGone: drawsGone)
        let y = inner.minY + max(0, ((inner.height - text.block.size.height) / 2).rounded())
        return Typesetter.Placed(content: text.content, block: text.block, align: s.textAlign, width: Double(inner.width), origin: CGPoint(x: inner.minX, y: y), view: s.counter.isEmpty ? view : nil)
    }

    func draw(_ glyph: LoomCounterRoll.Glyph, of placed: Typesetter.Placed, _ c: Canvas, in shown: ShownContent? = nil) {
        guard var span = placed.content.spans.first, let baseline = placed.block.baselines.first else { return }
        span.text = glyph.text
        let key = Typesetter.Key(spans: [span], width: .infinity, limit: 1, lineHeight: placed.content.lineHeight, secret: placed.content.secret)
        let block = shown?.glyph(key, type) ?? type.block(key)
        let left = Double(placed.origin.x) + placed.block.lead(0, width: placed.width, align: placed.align) + glyph.x
        let x = left + glyph.advance / 2, y = Double(placed.origin.y) + baseline - span.face.size * Self.capHeight / 2
        let pose = LoomContentPose(offset: glyph.pose.offset * (placed.block.ascent + placed.block.descent), scale: glyph.pose.scale, opacity: glyph.pose.opacity)
        let c = c.posed(pose, around: CGPoint(x: x, y: y))
        drawText(block, c, x: left, y: Double(placed.origin.y) + baseline - (block.baselines.first ?? baseline), width: glyph.advance, align: .start, tint: placed.content.tint)
    }

    private func draw(_ morph: HostedMorph, at origin: CGPoint, _ c: Canvas, _ visible: Area) {
        let letters = morph.letters, rest = morph.new.text.origin, opacities = letters.fillOpacities(at: time), new = c.moved(Double(origin.x - rest.x), Double(origin.y - rest.y), opacity: 1)
        func drawFills(under: Bool) {
            guard let opacities else { return }
            morph.old.drawFills(under: under, on: c.moved(Double(morph.shift.x), Double(morph.shift.y), opacity: opacities.leaving))
            morph.new.drawFills(under: under, on: new.moved(0, 0, opacity: opacities.entering))
        }
        drawFills(under: true)
        for step in letters.steps(at: time) {
            let side = step.isNew ? morph.new : morph.old
            draw(step, of: step.isNew ? letters.new : letters.old, byLines: opacities == nil, step.isNew ? new : c, visible) { c, letter in
                if opacities == nil { side.drawLines(around: letter, type, on: c) } else { side.draw(letter, type, on: c) }
            }
        }
        drawFills(under: false)
    }

    private func draw(_ step: LoomTextMorph.Step, of text: LoomTextMorph.Text, byLines: Bool, _ c: Canvas, _ visible: Area, _ paint: (Canvas, LoomTextMorph.Letter) -> Void) {
        let center = text.center(of: step.letter), x = Double(center.x), y = Double(center.y)
        var c = c.moved(step.pose.x, step.pose.y, opacity: step.pose.opacity)
        guard !byLines else {
            let band = c.points(c.pixels(c.t.area(text.frame(of: step.letter))))
            if band.touches(visible) { c.clipped(to: band) { paint($0, text.letters[step.letter]) } }
            return
        }
        c.t = Affine.translation(-x, -y).then(.scale(step.pose.scale, step.pose.scale)).then(.translation(x, y)).then(c.t)
        paint(c, text.letters[step.letter])
    }

    func drawText(_ block: TextBlock, _ c: Canvas, x: Double, y: Double, width: Double, align: Align, tint: Ink?, lines: Range<Int>? = nil) {
        c.struckText(block, x: x, y: y, width: width, align: align, tint: tint, lines: lines)
    }

    private static let capHeight = 0.7

    public func draw(_ placed: Typesetter.Placed, _ e: Element, _ c: Canvas, lines: Range<Int>? = nil, roll: (digits: TextRoll, progress: Double)? = nil) {
        let cut = roll == nil ? placed.cut : nil
        c.cut(to: cut) { paint(placed, e, $0, lines: lines, roll: roll) }
        guard mountEmoji != nil else { return }
        let pictures = shownEmoji?.block === placed.block ? shownEmoji?.pictures : nil
        c.cut(to: LoomTextOutset.emojiCut(cut, of: e)) { c in
            drawAttachments(placed, on: c) { name, mark, c, rect in
                if mark.isEmoji { draw(pictures?[mark.start], named: name, of: e, c, rect) }
            }
        }
    }

    private func paint(_ placed: Typesetter.Placed, _ e: Element, _ c: Canvas, lines: Range<Int>?, roll: (digits: TextRoll, progress: Double)?) {
        let block = placed.block, x = placed.origin.x, y = placed.origin.y
        quotes(placed, c)
        c.backgrounds(of: placed)
        if !e.style.glyphRange.isNull { spoil() }
        if let roll {
            draw(roll.digits, at: roll.progress, of: placed, c)
        } else if !e.style.glyphRange.isNull, let piece = type.piece(e.style.glyphRange, of: placed) {
            c.textPiece(piece, of: placed)
        } else {
            drawText(block, c, x: Double(x), y: Double(y), width: placed.width, align: placed.align, tint: placed.content.tint, lines: lines)
        }
        dust(e, c, placed)
        drawAttachments(placed, on: c) { name, mark, c, rect in
            if mark.isEmoji, mountEmoji != nil { return }
            let face = face(e, name)
            if isFixture, art == nil, images.art(face.name) == nil { return }
            image(e, face, c, rect, Radii())
        }
    }

    public func draw(_ placed: Typesetter.Placed, at origin: CGPoint, current: Ink, on c: Canvas) {
        let placed = Typesetter.Placed(content: placed.content, block: placed.block, align: placed.align, width: placed.width, origin: origin)
        c.backgrounds(of: placed)
        drawText(placed.block, c, x: Double(origin.x), y: Double(origin.y), width: placed.width, align: placed.align, tint: placed.content.tint)
        drawAttachments(placed, on: c) { name, _, c, rect in
            guard !name.isEmpty, rect.width > 0, rect.height > 0 else { return }
            draw(name, c, rect, Radii(), mode: "fit", current: current, tint: images.takesInk(name) ? current : nil)
        }
    }

    private func drawAttachments(_ placed: Typesetter.Placed, on c: Canvas, picture: (String, Mark, Canvas, CGRect) -> Void) {
        let x = placed.origin.x, y = placed.origin.y
        placed.forEachImage(placed.content.marks) { name, rect, mark in
            let place = mark.isEmoji ? rect : LoomInlineMediaFrame.onPixels(rect, scale: max(1, c.scale))
            picture(name, mark, c.forInlineImage(mark), place.offsetBy(dx: x, dy: y))
        }
    }

    private func dust(_ e: Element, _ c: Canvas, _ placed: Typesetter.Placed) {
        let hidden = placed.content.marks.filter { $0.spoiler && $0.shown < 1 }
        guard let shown = hidden.first?.shown else { return }
        cover(hidden.flatMap { placed.rects($0.start..<$0.end, for: .spoiler) }, c, palette.ink(foreground(e), "text").faded(1 - shown))
        if shown > 0 { again(1.0 / 60) }
    }

    func cover(_ rects: [CGRect], _ c: Canvas, _ ink: Ink) {
        guard !rects.isEmpty else { return }
        spoil()
        let dust = Dust(rects, on: c, in: window)
        scatter { dust.paint(c, ink, time: $0) }
    }

    private func blur(of e: Element, _ look: Look, _ shown: Moving?) -> Double {
        let limit = Double(limits.blur), own = min(limit, shown?.blur ?? look.blur)
        return min(limit, transitions.pose(e)?.blur.over(own) ?? own)
    }

    private func blursItself(_ e: Element) -> Bool {
        guard e.kind == .image, case .bitmap = images.art(e.style.image) else { return false }
        return LoomImagePlacement(e.style.contentMode)?.insets == nil
    }

    private func picture(_ e: Element, _ look: Look, _ c: Canvas, _ rect: CGRect, _ radii: Radii, blur: Double) {
        func paint(_ face: ShownContent.Face, on canvas: Canvas, leaves: Bool = false) {
            let (placed, target, corners) = symbolPlace(e, face.name, canvas, rect, radii)
            let first = look.first.map { FirstPicture.Request(first: $0, name: face.name, shade: leaves ? nil : FirstPicture.Shade(tint: face.tint, gray: e.style.linearGray, greyTint: e.style.greyTint)) }
            image(e, face, placed, target, corners, blur: blur, first: first)
        }
        let next = face(e, e.style.image)
        guard let shown = look.changes else { return paint(next, on: c) }
        if shown.show(next, e, images, size: restingSize ?? rect.size, turn: turn, at: time) { contentSteps += 1 }
        if shown.face != next { spoil() }
        guard let swap = shown.fade else { return paint(shown.face ?? next, on: c) }
        cross(swap.transition.move, swap.progress(at: time), by: rect.size, on: c, from: {
            if let old = swap.old { paint(old, on: $0, leaves: true) }
        }, to: { paint(shown.face ?? next, on: $0) })
        contentSteps += 1
        again(1.0 / 60)
    }

    func face(_ e: Element, _ name: String) -> ShownContent.Face {
        let s = e.style
        let state = state(of: e)
        var name = name, tint = state?.tint ?? palette.ink(s.tint)
        if let image = state?.image, !image.isEmpty { name = image }
        if case let .record(symbol) = s.symbol, Images.isSymbol(name), !images.drawsSymbol(name) {
            name = symbol["fallback"]?.asString ?? ""
            tint = tint ?? palette.ink(foreground(e), "accent")
        }
        return ShownContent.Face(name: name, tint: tint)
    }

    func image(_ e: Element, _ face: ShownContent.Face, _ c: Canvas, _ rect: CGRect, _ radii: Radii, blur: Double? = nil, first: FirstPicture.Request? = nil) {
        let s = e.style, name = face.name
        if !s.checkmark.isEmpty, !images.takesInk(name), images.symbolSize(name, e) == nil, let size = images.size(name), size.width > 0, size.height > 0, size != rect.size {
            let place = LoomImagePlacement.center.rect(of: size, in: rect)
            if s.clip { return c.clipping(rect, radii) { image(e, face, $0, place, Radii(), blur: blur, first: first) } }
            return image(e, face, c, place, radii, blur: blur, first: first)
        }
        let tint = face.tint ?? (first?.hasPicture != true && images.takesInk(name) && !s.originalColors ? palette.ink(foreground(e), "accent") : nil)
        guard !name.isEmpty, rect.width > 0, rect.height > 0 else { return }
        let blur = blur ?? look(e).blur
        func symbol() -> Bool { drawsSystemSymbol(e, name, c, rect, radii, tint ?? palette.ink(foreground(e), "accent"), blur: blur) }
        if isFixture, art == nil, images.art(name) == nil, !images.awaits(name) {
            if symbol() { return }
            if case .record = s.symbol { return }
            return standIn(c, rect, tint ?? palette.ink(foreground(e), "accent"))
        }
        draw(name, c, rect, radii, mode: s.contentMode, current: palette.ink(foreground(e), "text"), tint: tint, blur: blur, gray: s.linearGray && tint == nil, sampling: LoomImageSampling(s.sampling), first: first, symbol: symbol)
    }

    public func draw(_ name: String, _ c: Canvas, _ rect: CGRect, _ radii: Radii, mode: String, current: Ink, tint: Ink?, blur: Double = 0, gray: Bool = false, sampling: LoomImageSampling = .linear, first: FirstPicture.Request? = nil, symbol: () -> Bool = { false }) {
        if art != nil { spoil() }
        if art?(name, c, rect) == true || hosted(name, c, rect, radii, mode: mode, tint: tint, first: first) { return }
        let placement = LoomImagePlacement(mode) ?? .fit
        switch gray ? images.gray(name) : images.art(name) {
        case let .vector(vector, icon)?:
            func ink(_ ink: Ink) -> Ink { gray ? Ink(rgba: LoomLinearGray.rgba(ink.packed)) : ink }
            let size = images.size(name) ?? vector.size
            func body(_ c: Canvas, _ picture: CGRect) {
                var c = c, placed = picture
                let x = picture.width / size.width, y = picture.height / size.height
                if size.width > 0, size.height > 0, abs(x - y) > 1e-9 {
                    c.t = Affine.scale(Double(x), Double(y)).then(.translation(Double(picture.minX), Double(picture.minY))).then(c.t)
                    placed = CGRect(origin: .zero, size: size)
                }
                let parts = icon.parts(vector.size, in: placed)
                if let (plate, radii, color) = parts.plate { c.fill(plate, radii, palette.ink(color).map(ink)) }
                if let turn = parts.turn { c.t = turn.then(c.t) }
                c.vector(vector, parts.picture, current: ink(current), tint: tint ?? icon.tint.map { ink(palette.ink($0, "text")) })
            }
            let parts = parts(placement, of: size, in: rect, on: c)
            switch placement {
            case .fit, .stretch: parts.forEach { body(c, $0.picture) }
            default: c.clipping(rect, radii) { c in parts.forEach { part in c.clipping(part.target, Radii()) { body($0, part.picture) } } }
            }
        case let .bitmap(id, scale)?:
            let size = CGSize(width: Double(loom_image_width(id)) / scale, height: Double(loom_image_height(id)) / scale)
            let parts = parts(placement, of: size, in: rect, on: c), sliced = placement.insets != nil
            let soft: Bool
            if blur > 0 && !sliced {
                if !radii.isZero && placement.clips {
                    var drew = false
                    c.clipping(rect, radii) { drew = $0.blurred(id, rect, picture: parts[0].picture, radius: blur, time: time, tint: tint) }
                    soft = drew
                } else {
                    soft = c.blurred(id, rect, picture: parts[0].picture, radius: blur, time: time, tint: tint)
                }
            } else {
                soft = false
            }
            let shown = sliced || soft ? id : sampled(id, sampling, c, parts[0].picture)
            if sliced, size.width > 0 {
                c.clipping(rect, radii) { c in parts.forEach { _ = c.image(id, $0.target, picture: $0.picture, Radii(), time: time, tint: tint) } }
            } else if !soft, !c.image(shown, parts[0].target, picture: parts[0].picture, radii, time: time, tint: tint) {
                placeholder(name, c, rect, radii)
            }
            recordPicture(shown, tint: tint)
            if loom_image_duration(id) > 0, loom_image_frame_count(id) > 1 { pace(1.0 / 60) }
        case nil: if !images.awaits(name), !symbol() { placeholder(name, c, rect, radii, stays: images.isMissing(name)) }
        }
    }

    func state(of e: Element) -> (image: String, tint: Ink?)? {
        let s = e.style
        guard s.hasStateContent, let target = Self.stateTarget(e), !target.style.disabled else { return nil }
        if pressLook === target { return (s.pressImage, s.pressImage.isEmpty ? palette.ink(s.pressTint) : nil) }
        guard hoverContent === target else { return nil }
        return (s.hoverImage, s.hoverImage.isEmpty ? palette.ink(s.hoverTint) : nil)
    }

    private static func takesState(_ e: Element) -> Bool { e.kind == .button || e.style.onTap != nil }

    private static func stateTarget(_ e: Element) -> Element? { sequence(first: e, next: \.parent).first(where: takesState) }

    func changesContent(_ e: Element) -> Bool {
        func holds(_ e: Element) -> Bool {
            e.style.hasStateContent || shownChildren(e).contains { !Self.takesState($0.element) && holds($0.element) }
        }
        return Self.takesState(e) && holds(e)
    }

    private func parts(_ placement: LoomImagePlacement, of size: CGSize, in rect: CGRect, on c: Canvas) -> [(target: CGRect, picture: CGRect)] {
        guard case let .viewport(attached) = placement else { return placement.parts(of: size, in: rect, snapped: { c.snapped($0) }) }
        guard let scroll = c.viewport?.inverse else { return [(rect, rect)] }
        let box = c.place.then(scroll).bounds(rect), x = rect.width / box.width, y = rect.height / box.height
        guard box.width > 0, box.height > 0 else { return [(rect, rect)] }
        return [(rect, CGRect(x: rect.minX - (box.minX - attached.minX) * x, y: rect.minY - (box.minY - attached.minY) * y, width: attached.width * x, height: attached.height * y))]
    }

    func stencil(_ id: UInt32, _ size: CGSize, _ mode: String, _ c: Canvas, _ rect: CGRect, _ ink: Ink) {
        for (target, picture) in (LoomImagePlacement(mode) ?? .fit).parts(of: size, in: rect, snapped: { c.snapped($0) }) {
            _ = c.image(id, target, picture: picture, Radii(), time: time, tint: ink)
        }
        recordPicture(id, tint: ink)
    }

    private static let pairs: [(UInt32, UInt32)] = [(0xff885e, 0xff516a), (0xffcd6a, 0xffa85c), (0x82b1ff, 0x665fff), (0xa0de7e, 0x54cb68), (0x53edd6, 0x28c9b7), (0x72d5fd, 0x2a9ef1), (0xe0a2f3, 0xd669ed)]

    enum Stand {
        case empty, track, person(Gradient, initials: String)

        init(_ name: String) {
            guard name.contains("avatar") || name.contains("photo") || name.contains("peer") else {
                self = name.hasPrefix("icon.") ? .empty : .track
                return
            }
            let hash = name.unicodeScalars.reduce(UInt32(7)) { ($0 &* 31) &+ $1.value }
            let pair = Painter.pairs[Int(hash % UInt32(Painter.pairs.count))]
            let gradient = Gradient(stops: [(0, Ink(rgb: pair.0)), (1, Ink(rgb: pair.1))], angle: 180)
            let label = name.hasPrefix("avatar") ? name.split(separator: ":", maxSplits: 1).dropFirst().first : nil
            self = .person(gradient, initials: (label ?? "").split(separator: " ").prefix(2).compactMap(\.first).map(String.init).joined().uppercased())
        }
    }

    var placeholderTrack: Ink { palette.ink(.token("track"), "track").faded(0.6) }

    func stand(_ name: String) -> Stand {
        guard !isFixture, images.host == nil, !name.hasPrefix(LoomFlightRecord.ghostPrefix) else { return .empty }
        if let known = stands[name] { return known }
        if stands.count >= 1024 { stands.removeAll() }
        let made = Stand(name)
        stands[name] = made
        return made
    }

    private func standIn(_ c: Canvas, _ rect: CGRect, _ ink: Ink) {
        let turn = 2 * Double.pi / 180, reach = 0.3
        c.fill((0..<180).map { step in
            CGPoint(x: Double(rect.midX) + cos(Double(step) * turn) * Double(rect.width) * reach, y: Double(rect.midY) + sin(Double(step) * turn) * Double(rect.height) * reach)
        }, ink)
    }

    private func placeholder(_ name: String, _ c: Canvas, _ rect: CGRect, _ radii: Radii, stays: Bool = false) {
        if !stays { spoil() }
        switch stand(name) {
        case .empty: break
        case .track: c.fill(rect, radii, placeholderTrack)
        case let .person(gradient, initials):
            let round = abs(rect.width - rect.height) < 1 && radii.isZero ? Radii(Double(rect.width) / 2) : radii
            c.fill(rect, round, nil, gradient: gradient)
            guard !initials.isEmpty else { return }
            let face = Face(family: Palette.rounded, size: (Double(rect.height) * 0.42).rounded(), weight: 600)
            let block = type.line(initials, face, Ink(1, 1, 1))
            let top = Double(rect.midY) + face.size * Self.capHeight / 2 - (block.baselines.first ?? 0)
            c.text(block, x: Double(rect.minX), y: top, width: Double(rect.width), align: .center)
        }
    }

    static func source(_ e: Element) -> String { e.style.image.isEmpty ? e.style.text : e.style.image }

    private var restingSize: CGSize?

    private func asking(_ e: Element, _ look: Look, shown: CGSize, _ draw: () -> Void) {
        let size = e.layerFrame.size
        if look.asked != size, look.asked == nil || shown == size || !endsOutside(e) { look.asked = size }
        restingSize = look.asked
        draw()
        restingSize = nil
    }

    private func endsOutside(_ e: Element) -> Bool {
        !Self.window(e, bodies, scrollPaths).area(CGRect(origin: .zero, size: e.frame.size)).touches(Area(CGRect(origin: .zero, size: screen)), within: 60)
    }

    func hosted(_ name: String, _ c: Canvas, _ rect: CGRect, _ radii: Radii, mode: String, tint: Ink?, first: FirstPicture.Request? = nil) -> Bool {
        let asked = restingSize ?? rect.size, flying = flights?.picture(named: name) ?? swipes.picture(named: name).map { HostPicture(id: $0) }
        let picture = flying ?? images.hosted(name, asked, mode: mode), held = flying == nil ? first?.picture(picture?.isLent == true ? nil : picture, turn: turn) : nil
        guard let shown = held ?? picture else {
            let pending = images.hostHandles(name)
            recording?.pictures.append(RowRecording.Picture(id: 0, stamp: 0, hosted: (name, asked, mode), isPending: pending))
            return pending
        }
        func paint(_ picture: HostPicture, on c: Canvas) {
            let size = picture.size
            if size.width > 0 { _ = c.image(picture.id, rect, picture: (LoomImagePlacement(mode) ?? .fit).rect(of: size, in: rect), radii, time: time, tint: tint) }
        }
        if let leaving = shown.leaving {
            cross(.fade, leaving.arrival, by: rect.size, on: c, from: { paint(HostPicture(id: leaving.id, scale: leaving.scale), on: $0) }, to: { paint(shown, on: $0) })
            again(1.0 / 60)
        } else {
            paint(shown, on: c)
        }
        recordPicture(shown.id, tint: tint, hosted: (name, asked, mode), isHeld: held != nil)
        if let next = picture?.next { expect(next) }
        return true
    }

    private func media(_ e: Element, _ c: Canvas, _ rect: CGRect, _ radii: Radii, _ visible: Area) {
        let name = Self.source(e)
        if embed != nil { spoil() }
        if embed?(name, e, c, rect, radii, visible) == true { return }
        let generation = documentOnly ? nil : PictureSlot.generation(e)
        recording?.media.append((e, generation))
        if generation != nil { return }
        let mode = e.style.contentMode.isEmpty ? "fill" : e.style.contentMode
        let source = mediaPlayers.source(name)
        let tint = palette.ink(e.style.tint) ?? (source?.flags.contains("tint") == true ? palette.ink(e.style.foreground) : nil)
        if art != nil { spoil() }
        if art?(name, c, rect) == true || hosted(name, c, rect, radii, mode: mode, tint: tint) { return }
        let registered = source.flatMap(images.registeredPicture)
        let data = source?.isData == true && source?.kind == "lottie"
        guard let id = data ? registered?.image.id : images.picture(name) ?? source.flatMap({ images.picture($0.identity) }) else {
            if name.hasPrefix("chat-reaction-emoji:"), name.dropFirst(20).count == 1 {
                let block = type.line(String(name.dropFirst(20)), Face(family: Palette.system, size: Double(rect.height) * 0.86, weight: 400), Ink(0, 0, 0))
                return c.text(block, x: Double(rect.midX) - Double(block.size.width) / 2, y: Double(rect.midY) - Double(block.size.height) / 2, width: Double(block.size.width), align: .start)
            }
            if hostsContent?(e) == true { return spoil() }
            if !name.isEmpty, !rect.isEmpty, isFixture || images.host != nil { images.unboundMedia?(name) }
            Log.missing("media", name)
            return placeholder(name, c, rect, radii)
        }
        spoil()
        let size = CGSize(width: Double(loom_image_width(id)), height: Double(loom_image_height(id))), played = mediaPlayers.show(e, name, id, revision: registered?.revision, isGone: drawsGone, at: time)
        let picture = (LoomImagePlacement(mode) ?? .fill).rect(of: size, in: rect)
        if !c.image(sampled(id, LoomImageSampling(e.style.sampling), c, picture, registered: registered?.image), rect, picture: picture, radii, time: played?.time ?? time, tint: tint) {
            placeholder(name, c, rect, radii)
        }
        if played?.moves ?? (loom_image_duration(id) > 0 && loom_image_frame_count(id) > 1) { pace(1.0 / 60) }
    }

    private func divider(_ e: Element, _ c: Canvas, _ slot: CGRect, _ animated: Ink?) {
        let ink = animated ?? palette.ink(e.style.foreground ?? e.style.background, "separator")
        c.fill(RenderWindows.current.grid(density: c.scale).divider(slot, slot: slot.size, vertical: e.isInRow), ink)
    }

    func toggleChoice(_ e: Element) -> Bool? {
        guard let choice = toggleChoices[ObjectIdentifier(e)], choice.toggle === e else { return nil }
        return choice.side
    }

    func settleToggles() {
        for key in toggleChoices.keys where toggleChoices[key]?.outlivesRender() != true { toggleChoices[key] = nil }
    }

    private func toggle(_ e: Element, _ look: Look, _ c: Canvas, _ bounds: CGRect) {
        let drag = toggleDrag.flatMap { $0.element === e && $0.motion.isDragged ? $0.motion : nil }
        let on = drag?.side ?? toggleChoice(e) ?? (e.style.value != 0)
        let k = LoomToggleDrag.unit(bounds.size)
        let disabled = e.style.disabled
        let slide = look.slide ?? SwitchSlide()
        look.slide = slide
        slide.update(e, on: on, held: toggleDrag?.element === e && !disabled, offset: Double(drag?.offset ?? 0), unit: k, glass: glass.enabled && !reducesMotion, turn: turn, at: time, still: reducesMotion || PressFades.areInstant)
        if slide.isMoving { again(1.0 / 60) }
        let place = CGFloat(slide.place), lift = CGFloat(slide.lift)
        let track = LoomToggleDrag.trackFrame(in: bounds, unit: k)
        let ink = disabled ? palette.ink(e.style.disabledTint, "disabledTrack")
            : palette.ink(e.style.offTint, "toggleOff").mixed(palette.ink(e.style.tint, "accent").switchTrack, min(1, max(0, slide.place)))
        c.fill(track, Radii(Double(track.height) / 2), ink)
        let knob = LoomToggleDrag.knobFrame(in: track, place: place, lift: lift, offset: CGFloat(slide.offset), unit: k)
        var c = c
        if let lens = slide.lens.look(at: time), drawsLens(lens, of: e, c, at: lens.glass.frame.offsetBy(dx: knob.midX, dy: knob.midY)) { c.alpha *= lens.thumb }
        let solid = disabled ? LoomToggleDrag.disabledKnobAlpha : 1
        c.shadow(knob, radius: Double(knob.height) / 2, dx: 0, dy: 0.5, blur: 0.5, Ink(0, 0, 0, 0.12 * solid))
        c.fill(knob, Radii(Double(knob.height) / 2), Ink(1, 1, 1, solid))
    }

    private func progress(_ e: Element, _ c: Canvas, _ rect: CGRect) {
        let bar = LoomSliderLayout(.bar, in: rect.size, fraction: LoomSliderLayout.fraction(of: e.style)), radii = Radii(Double(rect.height) / 2)
        c.fill(bar.track.offsetBy(dx: rect.minX, dy: rect.minY), radii, palette.ink(e.style.background, "track"))
        c.fill(bar.fill.offsetBy(dx: rect.minX, dy: rect.minY), radii, palette.ink(e.style.tint ?? e.style.foreground, "accent"))
    }

    private func input(_ e: Element, _ c: Canvas, _ bounds: CGRect) {
        let active = field?.element === e ? field : nil
        let drop = (textDrag?.target ?? fieldDrop).flatMap { $0.field.element === e ? $0 : nil }
        let layout = FieldLayout(e, type, field: active ?? (e.kind == .searchField ? nil : drop?.field), texts: texts)
        var c = c
        if let search = layout.search {
            let shift = self.search(e, search, layout.block, c)
            c.t = Affine.translation(shift, 0).then(c.t)
        }
        c.clipping(layout.clip, Radii()) { inner in
            let inFront = active != nil && glass.keyWindow()
            if let edit = active?.edit {
                let ink = inFront ? palette.ink(.token("accent"), "accent").faded(0.3) : Ink(rgb: palette.isDark ? 0x464646 : 0xdcdcdc)
                for rect in layout.rects(edit.selection) { inner.fill(rect, ink) }
            }
            let dots = layout.dots
            for dot in dots { inner.fill(dot, Radii(Double(dot.width) / 2), Field.ink(e, palette)) }
            if dots.isEmpty, layout.search?.model.hasText != false { inner.text(layout.block, x: layout.left + layout.hang, y: layout.top, width: Double(layout.area.width), align: layout.align) }
            #if LOOM_PORTABLE
            if let marks = checkSpelling(active, e, layout)?.spelling.marks, !marks.isEmpty {
                let ink = palette.isDark ? Self.misspelled.dark : Self.misspelled.light
                for dot in layout.dots(under: marks) { inner.fill(dot, Radii(Double(dot.width) / 2), ink) }
            }
            #endif
            if let spot = drop?.spot { inner.fill(layout.caret(spot.offset, at: spot), palette.ink(e.style.caretColor, "accent")) }
            guard let active else { return }
            if active.blinks != inFront { (active.blinks, active.since) = (inFront, time) }
            let edit = active.edit
            for rect in layout.rects(edit.marked ?? 0..<0) {
                inner.fill(CGRect(x: rect.minX, y: rect.maxY - 1, width: rect.width, height: 1), palette.ink(foreground(e), "text"))
            }
            guard edit.selection.isEmpty, drop == nil, inFront else { return }
            let caret = layout.caret(edit.caret), ink = palette.ink(e.style.caretColor, "accent")
            blink(active.since ..< active.since + 0.5) { inner.fill(caret, ink) }
        }
    }

    func indicator(_ e: Element) -> Double {
        if bar.shown === e { return 1 }
        guard let scrolled, scrolled.element === e else { return 0 }
        return LoomScrollIndicator.strength(age: time - scrolled.at, style: ScrollBar.style(for: e))
    }

    private func scroller(_ e: Element, _ c: Canvas) {
        let strength = indicator(e)
        guard strength > 0, let track = ScrollBar.Track(e) else { return }
        let expanded = bar.shown === e, knob = track.rect(expanded: expanded)
        let style = track.style
        let ink: Ink
        if let style {
            let color = LoomScrollIndicator.color(dark: palette.isDark, style: style)
            let base = color.flatMap(Ink.init) ?? palette.ink(.token("secondary"), "secondary").opaque(0.6)
            ink = base.faded(strength)
        } else {
            ink = palette.ink(.token("text"), "text").faded(0.35 * strength)
        }
        if !expanded, let scrolled {
            let age = time - scrolled.at, hold = LoomScrollIndicator.holdTime(style: style)
            again(age < hold ? hold - age : 1.0 / 60)
        }
        c.fill(knob, Radii(Double(LoomScrollIndicator.radius(width: knob.width, expanded: expanded, style: style))), ink)
    }
}
