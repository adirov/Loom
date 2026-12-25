import CLoomHost
import Foundation
import LoomCore
import LoomGeometry
#if os(Linux) || os(Windows)
import struct LoomUI.LoomInkScene
#endif

struct ShownChildren: Sequence, IteratorProtocol {
    private let painter: Painter
    private let parent: Element
    private let children: [Element]
    private let isSorted: Bool
    private let chooses: Bool
    private let cutting: Bool
    private let pinned: Element?
    private let step: Int
    private var index: Int

    init(painter: Painter, parent: Element, children: [Element], isSorted: Bool, backwards: Bool, cutting: Bool) {
        self.cutting = cutting
        self.painter = painter
        self.parent = parent
        self.children = children
        self.isSorted = isSorted
        pinned = isSorted ? nil : painter.pin(of: parent)?.row
        chooses = !isSorted && (parent.kind == .fits || parent.kind.isTransparent && parent.layoutParentKind == .fits)
        step = backwards ? -1 : 1
        index = backwards ? children.count - 1 : 0
    }

    mutating func next() -> (element: Element, look: Look)? {
        while index >= 0, index < children.count {
            let child = children[index], look = painter.look(child)
            index += step
            if isSorted || child !== pinned && !(look.skipped && !(cutting && look.cuts)) && (!chooses || parent.hostsChosenAlternative(child)) { return (child, look) }
        }
        return nil
    }
}

final class Painter {
    let type: Typesetter
    let images: Images
    let animations: Animations
    let tilts: PointerTilts
    var bodies: ElementBodies? { didSet { tilts.bodies = bodies } }
    let cubes: Cubes
    let headers: LoomHeaderPins
    let transitions: Transitions
    var palette: Palette { type.palette }
    var scale: CGFloat = 1
    var time = 0.0 {
        didSet {
            active = isActive()
            dustClock.move(to: time, runs: active)
        }
    }
    var isActive: () -> Bool = { loom_host_active() }
    private var active = false
    private var dustClock = PausableTime()
    private var turnedSparks = TurnedSparks()
    private var concealed: [Concealed] = []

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
    func canPressGlass(_ element: Element, in root: Element) -> Bool {
        guard !element.kind.isTransparent, element.kind != .segments, !element.frame.isEmpty,
              GlassLook.isGlass(element.style.backdrop) else { return false }
        var current = element
        while true {
            guard !current.style.hidden, current.style.opacity > 0,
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
    private var window = CGRect.zero
    private(set) var screen = CGSize.zero
    var wallpapers: [ObjectIdentifier: WallpaperMotion] = [:]
    let portableFills: PortableFills
    var hovered: Element?
    var focusRing: (() -> KeyboardFocus.Ring?)?
    var overlays: ((Canvas) -> Double?)?
    var flights: Flights?
    var flightsPaint: ((Canvas) -> Void)?
    var pressed: Element?
    var scrub: (element: Element, fraction: Double)?
    var mediaOffset = 0.0
    var media: Double {
        get { time + mediaOffset }
        set { mediaOffset = newValue - time }
    }
    var presses = PressScales()
    var ripples = Ripples()
    var shakes = Shakes()
    var pulses = Pulses()
    let rowMoves = RowMoves()
    private weak var followed: LoomLayoutSession?
    private var exactFrames: Set<String> = []
    weak var carriedRow: Element?
    var field: Field?
    var selection: TextSelection?
    var textDrag: TextDrag?
    var selectionInk: ((Element) -> Ink?)?
    var found: [ObjectIdentifier: [FoundMark]] = [:]
    var reorder: Reorder?
    private var liftedCanvas: Canvas?
    var holdsRaised = false
    var holdsContent = false
    private var held: [Held] = []
    private var lifted: [Held] = []
    private var front: (root: Element, canvas: Canvas)?
    private var heldClips: [Held.Clip] = []
    var presentedElements: (() -> [Element])?
    private var presented: Set<ObjectIdentifier> = []
    private var isPresenting = false
    private var awaitsRaised = false
    private var beganAhead = false
    var asksFrame: (Double) -> Void = { loom_host_wake($0) }

    final class RaisedParts { fileprivate var held: [Held] = [] }

    fileprivate struct Held {
        typealias Clip = (canvas: Canvas, bounds: CGRect, radii: Radii)
        let element: Element
        let canvas: Canvas
        let visible: Area
        let clips: [Clip]
    }
    private var hidesDividers = false
    private var isCalm = false
    private var skipsContainers = false
    private var replays = false
    var reusesRows = true
    var reusesChildren = true
    private(set) var listed = 0
    var rows: [ObjectIdentifier: RowRecording] = [:]
    var recording: RowRecording?
    var spoils = 0
    var culls = 0
    var replayed = 0
    var lively: Set<ObjectIdentifier> = []
    var layers: [ObjectIdentifier: (element: Element?, parts: [LayerPart])] = [:]
    var rowsShown = 0
    var isListing = false
    var ancestry: (parent: ObjectIdentifier, turn: Int, isHovered: Bool, foreground: ColorRef?)?
    var timeEntry: TimeEntry?
    var stepThumbs: [ObjectIdentifier: StepThumb] = [:]
    var toggleDrag: ToggleDrag?
    var toggleChoices: [ObjectIdentifier: LoomToggleChoice] = [:]
    let texts = FieldTexts()
    var chartPointer = CGPoint.zero
    var art: ((String, Canvas, CGRect) -> Bool)?
    var menu: EditMenu? {
        didSet {
            if menu == nil, oldValue != nil { closingMenu = oldValue }
        }
    }
    var closingMenu: EditMenu?
    #if os(Linux) || os(Windows)
    var inkScene: LoomInkScene?
    var leftFields: [Field] = []
    #endif
    weak var leftPress: Element?
    var hoverColored: Element?
    var hoverContent: Element?
    let hoverColors: Bool
    let stateContent: Bool
    var fades = PressFades()
    var poses: [String: CardMotion.Pose] = [:]
    var departures: [Card] = []
    var drift = CGPoint.zero
    var holdsMenus = false
    var heldMenus: [() -> Void] = []
    var hostMenu: HostPanel?
    var segmentStrips: [ObjectIdentifier: SegmentStrip] = [:]
    var scrolled: (element: Element, at: Double)?
    let bar = ScrollBar()
    private(set) var strips: [ElementLink] = []
    let swipes: RowSwipes
    var spaceInks: ((Element, Value, CGFloat, CGFloat) -> [Ink])?
    let tabs: TabGroup?
    private var raisedTabs: TabGroup?
    let rowPins: RowPins?
    var embed: ((String, Element, Canvas, CGRect, Radii) -> Bool)?
    var scene: ((Element, Canvas, CGRect, Radii, Area) -> Void)?
    var game: ((Element, Canvas, CGRect, Area) -> Bool)?
    var confetti: ((Element, Canvas) -> Void)?
    var physicsLetters: ((Element, Typesetter.Placed, Canvas, Area) -> Bool)?
    private(set) var wake: Double?
    private(set) var paced: Double?
    private var stands: [String: Stand] = [:]
    var voiceBlobs: UInt64 = 0
    var reducesMotion = false
    var isFixture = false
    var hostsContent: ((Element) -> Bool)?
    var trusted = true
    var replicaLimit = LoomReplicas.limit(.app)
    var silhouetteLimit: CGFloat = 64
    var wall: () -> Double = { Date().timeIntervalSince1970 }
    var fireTimerEvents: [(Element, Int32, FireTimerEvent)] = []
    let mediaPlayers = MediaPlayers()

    var followsPointer = false
    var changingNodes: [Bool] = []
    var swappingNodes: [Bool] = []
    var nativeControls: Set<NodeKind> = []
    private(set) var turn = 0
    private var oldestTurn: Int { flights == nil && held.isEmpty && lifted.isEmpty && presented.isEmpty ? turn : turn - 1 }
    private(set) var contentSteps = 0
    let glass = GlassRenderer()
    let glassLabels = GlassLabels()
    var swells: [ObjectIdentifier: PressGlass] = [:]
    var externalGlassPresses: [ObjectIdentifier: ExternalGlassPress] = [:]
    var externalGlassPressTime = 0.0
    var segmented: [ObjectIdentifier: SegmentedGlass] = [:]
    var lenses: [ObjectIdentifier: LensGlass] = [:]
    var grouped: Set<ObjectIdentifier> = []
    var flatPanels = 0
    private(set) var showsGuarded = false
    private var isGuarded = false
    let clock: Clock
    let document: Document
    private let raisingPaths: [Bool]
    private let loweredPaths: [Bool]
    private let pinsHeaders: Bool
    private let blendPaths: [Bool]
    private var usesBlend: Bool { !blendPaths.isEmpty }
    private let usesMask: Bool
    private let repeats: Bool

    init(type: Typesetter, images: Images, clock: Clock = Clock(), document: Document) {
        self.document = document
        self.clock = clock
        hoverColors = document.uses(.hoverColor)
        stateContent = document.uses(.hoverImage, .pressImage, .hoverTint, .pressTint)
        swipes = RowSwipes(type: type, images: images, clock: clock)
        self.type = type
        self.images = images
        animations = Animations(document)
        tilts = PointerTilts(document)
        cubes = Cubes(document)
        tabs = TabGroup(document)
        rowPins = document.uses(.rowPin) ? RowPins() : nil
        loweredPaths = document.uses(.belowNatives) ? document.memoized("loweredPaths") { document.paths(to: document.nodes.map { $0.prop(.belowNatives) != nil }) } : []
        raisingPaths = document.uses(.zIndex) ? document.memoized("raisingPaths") { document.paths(to: document.nodes.map { $0.prop(.zIndex) != nil }) } : []
        pinsHeaders = document.uses(.sticky)
        blendPaths = document.uses(.blend) ? document.memoized("blendPaths") { document.paths(to: document.nodes.map { $0.prop(.blend) != nil }) } : []
        usesMask = document.uses(.mask)
        repeats = document.uses(.replicate)
        headers = LoomHeaderPins(document)
        transitions = Transitions(document)
        portableFills = PortableFills(document)
    }

    func again(_ seconds: Double) {
        spoil()
        wake = min(wake ?? seconds, seconds)
    }

    func pace(_ seconds: Double) {
        spoil()
        expect(seconds)
    }

    func expect(_ seconds: Double) {
        if seconds > 0.05 { wake = min(wake ?? seconds, seconds) } else { paced = min(paced ?? seconds, seconds) }
    }

    func paint(_ root: Element, size: CGSize, background: Ink, on canvas: Canvas = Canvas()) -> Double? {
        images.beginFrame()
        defer { images.endFrame() }
        (wake, paced) = (nil, nil)
        followPresented()
        (showsGuarded, isGuarded) = (false, false)
        if !beganAhead { strips.removeAll(keepingCapacity: true) }
        presses.removeSettled(at: time)
        fades.update(pressed: pressLook, at: time)
        ripples.removeSettled(at: time)
        shakes.removeSettled(at: time)
        pulses.removeSettled(at: time)
        rowMoves.removeSettled(at: time)
        animations.match(in: root, leaving: !transitions.isEmpty)
        if !beganAhead {
            beginAnimations(in: size)
            turn &+= 1
        }
        beganAhead = false
        tilts.begin(at: time, reducesMotion: reducesMotion)
        cubes.begin(at: time)
        animations.reordered = reorder.flatMap { $0.drag.isActive ? $0.container : nil }
        let exact = followed?.hostRules.fractionalFrameIDs ?? []
        if exact != exactFrames { rows.removeAll() }
        exactFrames = exact
        raisedTabs = tabs?.hasLens == true ? tabs : nil
        isCalm = tilts.isEmpty && cubes.isEmpty && swipes.isEmpty && presses.isEmpty && pressed == nil && fades.isEmpty && reorder == nil && textDrag?.isActive != true && tabs?.isEmpty != false && rowPins?.isFollowing != true && poses.isEmpty && rowMoves.isEmpty && pulses.isEmpty
        transitions.begin(root, size: size, scale: scale, at: time, rests: isFixture, order: ordered)
        prepareExternalGlassPresses(in: root)
        replays = reusesRows && isCalm && swells.isEmpty && externalGlassPresses.isEmpty && ripples.isEmpty && shakes.isEmpty && bodies == nil && flights == nil
        if !transitions.isEmpty {
            isCalm = false
            again(1.0 / 60)
        }
        skipsContainers = reusesChildren && !holdsContent && !usesBlend && !pinsHeaders && transitions.isEmpty && rowMoves.isEmpty && reorder == nil && tabs?.isEmpty != false && bodies == nil && confetti == nil && externalGlassPresses.isEmpty
        startRows()
        turnedSparks = TurnedSparks()
        mediaPlayers.inActiveWindow = glass.keyWindow()
        let bounds = CGRect(origin: .zero, size: size)
        window = canvas.place.bounds(bounds)
        screen = size
        canvas.fill(bounds, background)
        beginGlass()
        let look = look(root)
        liftedCanvas = nil
        (held, lifted, heldClips, front) = ([], [], [], holdsContent ? (root, canvas) : nil)
        if !look.hidden { draw(root, look, canvas, canvas.t.area(bounds)) }
        if let reorder, let liftedCanvas { lift(reorder, liftedCanvas) }
        if !effectClocks.isEmpty { effectClocks = effectClocks.filter { $0.value.isNeeded } }
        let oldest = oldestTurn
        if particleOverlays.values.contains(where: { $0.turn < oldest }) {
            particleOverlays = particleOverlays.filter { $0.value.turn >= oldest }
        }
        if !wallpapers.isEmpty { wallpapers = wallpapers.filter { $0.value.turn >= oldest } }
        if !restless.isEmpty { restless = restless.filter { $0.value >= oldest } }
        if !refused.isEmpty { refused = refused.filter { $0.value.turn >= oldest } }
        if portableFills.finish(turn: oldest) { again(1.0 / 60) }
        if !holdsContent { paintFront(root, on: canvas) }
        awaitsRaised = !held.isEmpty || !presented.isEmpty
        glass.end(keepingLast: oldestTurn < turn)
        if flights == nil, !awaitsRaised, lifted.isEmpty { animations.end() }
        return wake
    }

    private func paintFront(_ root: Element, on canvas: Canvas) {
        if let ring = focusRing?() {
            canvas.fill(ring.frame, Radii(ring.radius).clamped(ring.frame.size), nil, border: 2, borderInk: palette.ink(.token("accent"), "accent").faded(0.6))
        }
        rowMoves.paint(on: canvas, at: time)
        if let next = overlays?(canvas) { again(next) }
        paintDepartures(on: canvas)
        flightsPaint?(canvas)
        if !holdsMenus { paintMenus(on: canvas) }
        hostMenu?.paint(with: self, over: root, on: canvas)
    }

    func paintLifted(in rect: CGRect, _ radii: Radii, on canvas: Canvas) {
        let parts = lifted
        lifted = []
        paint(parts, holdingRaised: holdsRaised, in: rect, radii, on: canvas) {
            if !isBetweenFrames, let front { paintFront(front.root, on: front.canvas) }
        }
        finishContent()
    }

    private func finishContent() {
        guard !isBetweenFrames else { return }
        front = nil
        if !awaitsRaised, flights == nil { animations.end() }
    }

    var awaitsParts: Bool { awaitsRaised || !lifted.isEmpty }

    func finishLifted() {
        guard !lifted.isEmpty else { return }
        lifted = []
        finishContent()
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

    func paintRaised(in rect: CGRect, _ radii: Radii, on canvas: Canvas) {
        paint(held, holdingRaised: false, in: rect, radii, on: canvas) {}
        held = []
        if presented.isEmpty { finishRaised() }
    }

    func paint(_ presented: RaisedLayer.Presented, in rect: CGRect, _ radii: Radii, on canvas: Canvas) -> Bool {
        let (e, parts, seen) = (presented.element, presented.parts, showsGuarded), wasPresenting = isPresenting
        (isPresenting, showsGuarded) = (true, false)
        defer { (isPresenting, showsGuarded) = (wasPresenting, seen || showsGuarded) }
        paintingApart(holdingRaised: !presented.isForeground) {
            canvas.clipping(rect, radii) { clipped in
                guard !presented.isForeground else { return paint(parts.held) }
                let look = look(e), outer = held
                guard !look.skipped else { return }
                (held, heldClips) = ([], [])
                isGuarded = sequence(first: e, next: \.parent).contains { $0.style.preventsCapture }
                _ = animated(e)
                let slid = animations.slid(e), corner = CGPoint(x: rect.minX + presented.origin.x - e.frame.minX - slid.x, y: rect.minY + presented.origin.y - e.frame.minY - slid.y)
                var inner = clipped
                inner.t = canvas.t.moved(Double(corner.x), Double(corner.y))
                draw(e, look, inner, canvas.t.area(rect), raised: !e.style.aboveNatives)
                parts.held = held
                held = outer
            }
        }
        return showsGuarded
    }

    private func paint(_ parts: [Held], holdingRaised: Bool, in rect: CGRect, _ radii: Radii, on canvas: Canvas, then finish: () -> Void) {
        paintingApart(holdingRaised: holdingRaised) {
            canvas.clipping(rect, radii) { _ in
                paint(parts)
                finish()
            }
        }
    }

    private func paintingApart(holdingRaised: Bool, _ body: () -> Void) {
        let outer = (wake, paced, holdsRaised, holdsContent, replays, isGuarded, heldClips)
        (wake, paced, holdsRaised, holdsContent, replays) = (nil, nil, holdingRaised, false, false)
        defer {
            if !isBetweenFrames {
                if let wake { asksFrame(wake) }
                if let paced { loom_host_pace(paced) }
            }
            (wake, paced, holdsRaised, holdsContent, replays, isGuarded, heldClips) = outer
        }
        body()
    }

    private func paint(_ parts: [Held]) {
        func draw(_ part: Held, through clips: ArraySlice<Held.Clip>) {
            guard let clip = clips.first else { return self.draw(part.element, look(part.element), part.canvas, part.visible, raised: true) }
            clip.canvas.clipping(clip.bounds, clip.radii) { _ in draw(part, through: clips.dropFirst()) }
        }
        for part in parts {
            isGuarded = sequence(first: part.element, next: \.parent).contains { $0.style.preventsCapture }
            heldClips = part.clips
            draw(part, through: part.clips[...])
        }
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
        let (seen, scrolled) = (showsGuarded, strips.count)
        if isStretched, canvas.turned(visible, { draw(e, look(e), $0, $1, raised: true) }) { return }
        rewind(seen, scrolled)
        draw(e, look(e), canvas, visible, raised: true)
    }

    func betweenFrames(holdingRaised: Bool = false, holdingContent: Bool = false, embed inner: ((String, Element, Canvas, CGRect, Radii) -> Bool)?, _ draw: () -> Void) {
        let kept = (wake, paced, showsGuarded, strips, flights, embed, replays, skipsContainers, isBetweenFrames, holdsRaised, holdsContent)
        (flights, embed, replays, skipsContainers, isBetweenFrames, holdsRaised, holdsContent) = (nil, inner, false, false, true, holdingRaised, holdingContent)
        draw()
        (wake, paced, showsGuarded, strips, flights, embed, replays, skipsContainers, isBetweenFrames, holdsRaised, holdsContent) = kept
    }

    func look(_ e: Element) -> Look {
        let kept = e.renderObject
        if let known = (kept as? Look), known.stamp == e.styleStamp, known.palette == type.generation { return known }
        let made = Look(e, palette, type.generation)
        if kept == nil || kept is Look { e.renderObject = made }
        made.checkmark = (kept as? Look)?.checkmark
        made.slide = (kept as? Look)?.slide
        if made.path != nil { made.pathText = (kept as? Look)?.pathText }
        if SeekBar.isLinear(e) { made.linear = (kept as? Look)?.linear }
        if e.kind == .codeField { made.digits = (kept as? Look)?.digits ?? CodeDigits(e) }
        if changingNodes.indices.contains(Int(e.node)), changingNodes[Int(e.node)] { made.changes = (kept as? Look)?.changes ?? ShownContent(e) }
        made.roll = (kept as? Look)?.roll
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

    private func raises(_ e: Element) -> Bool { !raisingPaths.isEmpty && raisingPaths[Int(e.node)] && e.raisesChildren }

    func showsAll(_ e: Element) -> Bool {
        switch e.kind {
        case .fits, .hscroll: return false
        case .forEach: return e.layoutParentKind != .fits && pin(of: e) == nil
        case .conditional, .group, .bind: return e.layoutParentKind != .fits
        default: return !headers.mayPin(in: e)
        }
    }

    func shownChildren(_ e: Element, backwards: Bool = false, cutting: Bool = false) -> ShownChildren {
        let isSorted = e.isPager || raises(e) || rowMoves.hasLifts
        return ShownChildren(painter: self, parent: e, children: isSorted ? ordered(e) : e.children, isSorted: isSorted, backwards: backwards, cutting: cutting)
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
        guard let turn else { return Self.pose(e, in: e.layerFrame, bodies) }
        return bodies?.placement(of: e)?.pose(turn, frame) ?? turn.pose(frame)
    }

    static func window(_ e: Element, _ bodies: ElementBodies? = nil) -> Affine {
        var pose = pose(e, bodies), child = e
        while let x = child.parent {
            pose = pose.pinned(child, in: x).inside(x, bodies)
            if !x.kind.isTransparent { pose = pose.then(self.pose(x, bodies)) }
            child = x
        }
        return pose
    }

    static func content(_ e: Element, _ bodies: ElementBodies?) -> Affine {
        Affine().inside(e, bodies).then(window(e, bodies))
    }

    func pose(_ e: Element, stableAnchor: CGPoint? = nil) -> Affine {
        if let stableAnchor {
            let turned = e.clickTurnFrame
            let shift = Affine.translation(Double(e.frame.minX - turned.minX), Double(e.frame.minY - turned.minY))
            if let own = stablePanelPose(e, in: turned, anchor: shift.apply(stableAnchor)) {
                return shifted(e, turned.origin == e.frame.origin ? own : shift.then(own))
            }
        }
        return shifted(e, Self.pose(e, bodies))
    }

    func layer(_ e: Element, stableAnchor: CGPoint? = nil) -> Affine {
        if let stableAnchor, let own = stablePanelPose(e, in: e.layerFrame, anchor: stableAnchor) { return shifted(e, own) }
        return shifted(e, Self.pose(e, in: e.layerFrame, bodies))
    }

    private func stablePanelPose(_ e: Element, in rect: CGRect, anchor: CGPoint) -> Affine? {
        #if !os(Android)
        guard let panels = bodies as? ScenePanels, e.style.panel3d != .null else { return nil }
        let point = CGPoint(x: anchor.x + swipes.offset(e), y: anchor.y)
        if let placed = panels.placement(of: e, stableAnchor: point) { return placed.pose(Turn(e), rect) }
        return Cubes.Face(e)?.pose(rect) ?? Turn(e).pose(rect)
        #else
        return nil
        #endif
    }

    private func shifted(_ e: Element, _ pose: Affine) -> Affine {
        let offset = swipes.offset(e), own = offset == 0 ? pose : Affine.translation(Double(offset), 0).then(pose)
        return rowPins?.shift(of: e).map { own.then(.translation(0, Double($0))) } ?? own
    }

    private func gather(_ e: Element, into siblings: inout [Element]) {
        let lifted = reorder.flatMap { $0.drag.isActive ? $0.loop : nil }, pinned = pin(of: e)?.row
        for c in e.children where c !== pinned && !look(c).skipped && e.hostsChosenAlternative(c) {
            if !c.kind.isTransparent || c.style.zIndex != 0 || c === lifted || e === lifted { siblings.append(c) } else { gather(c, into: &siblings) }
        }
    }

    func ordered(_ e: Element) -> [Element] {
        var children: [Element] = []
        if e.isPager { children = e.layoutChildren.filter { e.pageAttached($0) && !look($0).skipped } } else { gather(e, into: &children) }
        let stacked = Element.stackedByDepth(children)
        guard rowMoves.hasLifts else { return stacked }
        return stacked.filter { !rowMoves.isLifted($0) } + stacked.filter(rowMoves.isLifted)
    }

    func below(_ target: Element?, _ e: Element) -> Bool {
        target.map { e === $0 || e.isDescendant(of: $0) } ?? false
    }

    private var entering: (children: [Element], opacity: Double)?
    private var goneForeground: ColorRef?
    private var drawsGone = false
    private var isBetweenFrames = false

    private func foreground(_ e: Element) -> ColorRef? { e.effectiveForeground ?? goneForeground }

    private func drawChildren(_ e: Element, _ look: Look, _ canvas: Canvas, _ bounds: CGRect, _ radii: Radii, _ visible: Area) {
        guard let children = look.children, let swap = children.swap else { return drawChildren(e, canvas, visible) }
        let calm = (isCalm, replays)
        (isCalm, replays) = (false, false)
        defer { (isCalm, replays) = calm }
        if let card = swap.card(at: time) {
            canvas.clipping(bounds, radii, mixes: usesBlend && blendPaths[Int(e.node)]) { face in
                if card.showsOld { drawOld(children, of: e, face, visible) } else { drawChildren(e, face, visible) }
                face.fill(bounds, radii, Ink(0, Double(0x3a) / 255, Double(0x80) / 255, card.shade))
            }
            return
        }
        let (old, new) = swap.poses(at: time), width = Double(bounds.width), height = Double(bounds.height), outer = entering
        drawOld(children, of: e, canvas.moved(old.x * width, old.y * height, opacity: old.opacity), visible, onlyGone: swap.fades)
        entering = swap.fades ? (children.entered, new.opacity) : nil
        drawChildren(e, swap.fades ? canvas : canvas.moved(new.x * width, new.y * height, opacity: new.opacity), visible)
        entering = outer
    }

    private func drawOld(_ children: SwappedChildren, of e: Element, _ canvas: Canvas, _ visible: Area, onlyGone: Bool = false) {
        let outer = (goneForeground, drawsGone), scrolled = strips.count, canvas = viewed(e, canvas)
        goneForeground = foreground(e)
        for child in children.old where child.isGone || !onlyGone {
            let look = look(child.element), now = (child.isGone ? nil : animated(child.element)?.frame.origin) ?? child.element.layerFrame.origin
            guard !look.skipped else { continue }
            drawsGone = outer.1 || child.isGone
            draw(child.element, look, canvas.moved(Double(child.origin.x - now.x), Double(child.origin.y - now.y), opacity: 1), visible)
        }
        (goneForeground, drawsGone) = outer
        strips.removeSubrange(scrolled...)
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
        if skipsContainers, showsPlainly(e) {
            listed += 1
            let isListed = isListing
            var parent = e, isInLoop = false
            defer { isListing = isListed }
            for child in e.layoutChildren {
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
        defer { confetti?(e, canvas) }
        if isCalm, !usesBlend, showsPlainly(e) {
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
            for pin in pins(in: e) { draw(pin.row, look(pin.row), pin.canvas(canvas, slid: animations.scrolled.slide.y), visible) }
            if raisedTabs == nil, let tab = tabs?.pickup, tab.layoutParent === e { draw(tab, look(tab), canvas, visible, raised: true) }
        }
        defer { drawLeaving(transitions.leaving(lastIn: e), of: e, canvas, visible) }
        guard usesBlend, e.children.contains(where: { look($0).cuts }) else {
            let isListed = isListing
            defer { isListing = isListed }
            for (child, look) in shownChildren(e) {
                if replays, let own = child.parent { isListing = isListed || own !== e && isLooped(own, in: e) }
                draw(child, look, canvas, visible)
            }
            return
        }
        let area = canvas.t.area(CGRect(origin: .zero, size: e.frame.size)).shared(visible)
        guard !area.isEmpty else { return }
        func paint(cutting: Bool) {
            for (child, look) in shownChildren(e, cutting: cutting) {
                if look.cuts { cut(child, look, canvas, visible) } else { draw(child, look, canvas, visible) }
            }
        }
        let (seen, scrolled) = (showsGuarded, strips.count)
        let grouped = canvas.grouped(area, clears: true) {
            paint(cutting: true)
            return canvas.finish(.over)
        }
        guard !grouped else { return }
        rewind(seen, scrolled)
        paint(cutting: false)
    }

    private func drawLeaving(_ elements: [Element], of host: @autoclosure () -> Element?, _ canvas: Canvas, _ visible: Area) {
        guard !elements.isEmpty else { return }
        let outer = (goneForeground, drawsGone, isListing), scrolled = strips.count
        (goneForeground, drawsGone, isListing) = (host().flatMap(foreground), true, false)
        for e in elements { draw(e, look(e), canvas, visible) }
        (goneForeground, drawsGone, isListing) = outer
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
    private var blurDepth = 0
    private var restless: [ObjectIdentifier: Int] = [:]
    private var refused: [ObjectIdentifier: (turn: Int, blends: Int)] = [:]
    private var blends = 0
    private var maskOwner: Element?
    private var isCopying = false

    private var takesRows: Bool { replays && recording == nil && !isCopying && bendCapture == .idle && blurDepth == 0 && maskOwner == nil && shaded == nil && !isGuarded && !hidesDividers }

    func draw(_ e: Element, _ look: Look, _ canvas: Canvas, _ visible: Area, raised: Bool = false) {
        if hidesDividers, e.kind == .divider { return }
        if drawsGone, animations.isTaken(e) { return }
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

    private func drawAfresh(_ e: Element, _ look: Look, _ canvas: Canvas, _ visible: Area, raised: Bool = false) {
        if look.holdsBody, isUnseen(e) { return }
        if !raised, !isPresenting, !presented.isEmpty, isPresented(e) { return }
        if holdsRaised, !raised, e.style.aboveNatives, !drawsGone {
            spoil()
            if canvas.isFlat, canvas.place.isStraight { needsWindow = true }
            held.append(Held(element: e, canvas: canvas, visible: visible, clips: heldClips))
            return
        }
        let holdsParts = holdsContent
        defer { holdsContent = holdsParts }
        if holdsParts, e.style.belowNatives { holdsContent = false } else if holdsParts, !raised, !drawsGone, !leadsBelow(e) {
            spoil()
            if canvas.isFlat, canvas.place.isStraight { needsWindow = true }
            lifted.append(Held(element: e, canvas: canvas, visible: visible, clips: heldClips))
            return
        }
        if let flights, flights.holdsBack(e) { return }
        if !concealed.isEmpty, concealed.contains(where: { $0.element === e }) { return }
        if !rowMoves.isEmpty, carried(e, canvas, { drawAfresh(e, look, $0, visible, raised: raised) }) { return }
        var canvas = shaken(e, canvas), c = canvas
        if isCalm, look.isPlain, look.children == nil, !isGuarded, swells.isEmpty, externalGlassPresses.isEmpty, !e.rightToLeft, canvas.t.isEven, animations.leaves(e) {
            let frame = e.layerFrame, leaf = !e.hasChildren
            c.t = canvas.t.moved(frame.origin.x.native, frame.origin.y.native)
            if look.isFrameOnly { return leaf ? () : drawChildren(e, c, visible) }
            let bounds = CGRect(origin: .zero, size: frame.size)
            if (look.clips || leaf) && !c.t.area(bounds).touches(visible, within: 60) { return cull() }
            return paint(e, look, nil, c, bounds, look.radii(e, frame.size), resting: c.place, visible)
        }
        if !raised, let tabs, tabs.pickup === e { return }
        arrive(e, in: canvas.place)
        let moving = transitions.pose(e)
        if let offset = moving?.offset { canvas.t = canvas.t.moved(Double(offset.x), Double(offset.y)) }
        if raisedTabs == nil, let tabs, e === tabs.container, e !== tabs.group { drawMarker(tabs, canvas.moved(Double(e.frame.minX), Double(e.frame.minY), opacity: 1)) }
        let leaf = !e.hasChildren
        let (shown, wakesUnlessCulled) = animated(e, deferringWake: leaf)
        var culled = false
        defer { if wakesUnlessCulled, !culled { again(1.0 / 60) } }
        let swipe = swipes.swipe(e), tab = tabs?.pose(of: e, at: time), pin = rowPins?.pose(of: e, at: time)
        if tab?.moves == true || pin?.moves == true { again(1.0 / 60) }
        if look.oneSided, (shown?.turn ?? Turn(e)).facesAway { return }
        let frame = shown?.frame ?? e.layerFrame, side = cubes.face(e), turned = side?.face.pose(frame)
        if let side, let turned {
            if side.moving { again(1.0 / 60) }
            guard side.face.shows(turned) else { return }
        }
        c.alpha *= pulsed(e) ?? side?.face.opacity ?? shown?.opacity ?? look.opacity
        if let entering, entering.children.contains(where: { $0 === e }) { c.alpha *= entering.opacity }
        if let moving { c.alpha *= moving.opacity }
        if replays, moving != nil || frame.origin != e.layerFrame.origin { replays = false }
        let tilt = tilts.tilt(e, palette, type.generation)
        if let tilt {
            if tilt.moving { again(1.0 / 60) }
            guard tilt.visible else { return }
        }
        let opacity = c.alpha
        dim(e, &c)
        let cardPose = poses.isEmpty ? nil : poses[e.style.id]
        if let cardPose {
            c.alpha *= cardPose.opacity
            again(1.0 / 60)
        }
        guard c.alpha > 0.001 || cardPose != nil || moving != nil && !drawsGone && animations.matchesViews else { return }
        var bend: Homography?
        if turned != nil || shown != nil || swipe != nil || tab != nil || pin != nil || look.moves(e) {
            let posture = shown?.turn, own = turned ?? pose(e, posture, frame)
            c.t = (tab.map { own.then($0.pose.affine(e, frame)) } ?? own).then(.translation(0, Double(pin?.shift ?? 0))).then(canvas.t)
            if side != nil || posture?.isDeep ?? (look.hasMatrix || e.style.rotation3D != .null), bodies?.placement(of: e) == nil {
                let rest = (tab?.pose.affine(e, frame) ?? .scale(1, 1)).then(.translation(0, Double(pin?.shift ?? 0))).then(canvas.t)
                bend = .bend(own, side.map { $0.face.whole(frame) } ?? (posture ?? Turn(e)).whole(frame), before: rest)
            }
            if posture?.matrix != nil || look.hasMatrix, own.inverse == nil { return }
        } else {
            c.t = canvas.t.moved(frame.origin.x.native, frame.origin.y.native)
        }
        if let cardPose { c.t = c.t.moved(cardPose.x, cardPose.y) }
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
        if !swells.isEmpty, let press = pressState(e) { c.t = Self.swell(press.scale, frame.size).then(c.t) }
        let bounds = CGRect(origin: .zero, size: frame.size)
        let area = c.t.area(bounds)
        if !drawsGone, !isBetweenFrames, animations.matches(e) {
            spoil()
            animations.note(e, c.place.bounds(bounds), e.kind == .circle ? look.radii(e, frame.size) : shown?.radii.clamped(frame.size) ?? look.radii(e, frame.size))
        }
        let blur = shown?.blur ?? look.blur
        if (look.clips || leaf) && look.path == nil && !area.touches(visible, within: 60 + 3 * blur * c.t.magnitude) && (bend == nil || !c.reaches(visible.wider(60 + 3 * blur * c.t.magnitude), bounds, bend)) {
            culled = true
            return cull()
        }
        let wasGuarded = isGuarded
        isGuarded = wasGuarded || look.guarded
        defer { isGuarded = wasGuarded }
        if let children = look.children {
            children.follow(e, turn: turn, at: time)
            if children.swap != nil { again(1.0 / 60) }
            if let card = children.swap?.card(at: time) {
                let turn = Turn(card), pose = turn.pose(bounds)
                bend = .bend(pose, turn.whole(bounds), before: c.t, bend)
                c.t = pose.then(c.t)
            }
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
                let (id, seen, scrolled) = (ObjectIdentifier(e), showsGuarded, strips.count)
                let isDrawn = restless[id] == nil ? c.softened(blur, bounds, visible, content) : false
                if isDrawn == true {
                    blurDepth -= 1
                    return
                }
                if isDrawn == false { restless[id] = turn }
                rewind(seen, scrolled)
            }
            loom_blur_begin()
            body()
            _ = loom_blur_end(Float(blur * c.t.magnitude))
            blurDepth -= 1
        }
        let (seen, scrolled) = (showsGuarded, strips.count)
        let turns = !c.t.isEven && (look.blend == nil || !c.t.isStraight)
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
                let outer = needsWindow, reads = !c.isFlat && c.t.isStraight, parts = held.count
                needsWindow = false
                let tilted = c.tilted(visible, bounds, bend) { canvas, visible in
                    content(canvas, visible)
                    return !(reads && needsWindow)
                }
                let staysInPlace = reads && needsWindow, mixes = blends > 0 && !needsWindow && !isCopying
                needsWindow = outer || needsWindow
                if tilted { return true }
                rewind(seen, scrolled)
                held.removeSubrange(parts...)
                if staysInPlace { return false }
                (isRefused, blends) = (mixes, 0)
            }
            guard turns else { return false }
            if c.turned(visible, content) { return true }
            rewind(seen, scrolled)
            return false
        }
        let fadesView = c.alpha < canvas.alpha * 0.999
        if let blend = look.blend, turns || tilt?.color != nil || bend != nil || blurs || !leaf || look.draws || !e.style.pathData.isEmpty || fadesView || !Self.mixesFill(e.style) {
            let mixed = c.mixed(e, blend) { canvas in
                glass.capture {
                    softened {
                        if !drawsTurned(canvas) { content(canvas, visible) }
                    }
                }
            }
            if mixed { return }
            rewind(seen, scrolled)
        }
        softened {
            if drawsTurned(c) { return }
            if fadesView, !leaf || tilt?.color != nil || shown != nil || look.hasParticleOverlay || look.surface.isSeen || look.hasStateColor || look.draws && ![.text, .image, .media, .svg].contains(e.kind) {
                let faded = c.faded { canvas in
                    glass.capture { content(canvas, visible) }
                }
                if faded { return }
                rewind(seen, scrolled)
            }
            if cardPose != nil { c.alpha = max(c.alpha, 0.0019) }
            content(c, visible)
        }
    }

    private static func scaled(_ scale: Double, _ e: Element, _ frame: CGRect) -> Affine {
        let anchor = e.style.transformAnchor, x = Double(frame.width * anchor.x), y = Double(frame.height * anchor.y)
        return Affine.translation(-x, -y).then(.scale(scale, scale)).then(.translation(x, y))
    }

    private func rewind(_ seen: Bool, _ scrolled: Int) {
        showsGuarded = seen
        if strips.count > scrolled { strips.removeLast(strips.count - scrolled) }
    }

    private func compose(_ e: Element, _ look: Look, _ shown: Moving?, _ c: Canvas, _ bounds: CGRect, _ radii: Radii, resting: Affine, _ visible: Area) {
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
            let (seen, scrolled) = (showsGuarded, strips.count)
            let isMasked = masked(e, mask, c, bounds, visible) { paint(e, look, shown, c, bounds, radii, resting: resting, visible) }
            guard !isMasked else { return }
            rewind(seen, scrolled)
            if look.draws { content(e, look, c, bounds, look.padding, radii, visible, shown, blurred: false) }
            if e.hasChildren { drawChildren(e, look, c, bounds, radii, visible) }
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
            if shown == nil, fills(mask, e, look, c, bounds, radii), !mask.isImage { return }
            if !(mask.isImage && fills(mask, e, look, c, bounds, radii)) {
                func body() {
                    let outer = maskOwner
                    maskOwner = e
                    paint(e, look, shown, c, bounds, radii, resting: resting, visible)
                    maskOwner = outer
                }
                let (seen, scrolled) = (showsGuarded, strips.count)
                guard !masked(e, mask, c, bounds, visible, body) else { return }
                rewind(seen, scrolled)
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
        var surface = c
        surface.blend = c.mixing !== e ? look.blend : nil
        switch look.surface {
        case _ where shown != nil || look.hasStateColor && (pressLook === e || hoverColored === e): finishSurface = box(e, look, surface, bounds, radii, shown, resting: resting, in: visible, blurred: &blurred)
        case .none: break
        case let .plain(ink, border, line):
            surface.fill(bounds, radii, ink)
            if border > 0 { plainBorder = (border, line) }
        case let .custom(box?): finishSurface = box.paint(surface, bounds, radii, palette)
        case .custom: finishSurface = box(e, look, surface, bounds, radii, resting: resting, in: visible, blurred: &blurred)
        }
        if look.draws {
            let area = shown == nil ? bounds : contentBounds(e, bounds)
            func paint(_ c: Canvas) { content(e, look, c, area, look.padding, radii, visible, shown, blurred: blurred) }
            if let cut = Self.contentClip(e, look, radii) {
                c.clipping(bounds, cut, paint)
            } else {
                paint(c)
            }
        }
        if look.hasParticleOverlay {
            if look.bounded {
                c.clipping(bounds, radii) { particleOverlay(e, $0, bounds) }
            } else {
                particleOverlay(e, c, bounds)
            }
        }
        if !leaf, e.kind != .scene3D {
            if look.groups, glass.enabled {
                if look.clips { c.clipping(bounds, radii) { group(e, $0) } } else { group(e, c) }
            }
            let scrolls = e.kind.isScroll
            if e.isPager, e.pagerOffset == 0 { e.pagerKeep = -1 }
            if e.kind == .hscroll {
                strips.append(e.link)
                _ = e.takeRevealAnimation()
            }
            if look.clips || scrolls {
                let area = c.t.area(bounds)
                let holdsParts = (holdsRaised || holdsContent) && look.clips
                if holdsParts { heldClips.append((c, bounds, radii)) }
                defer { if holdsParts { heldClips.removeLast() } }
                func descend(_ clipped: Canvas, _ area: Area, source: Bool = false) {
                    var inner = clipped
                    let outer = animations.scrolled
                    if scrolls {
                        if animations.enter(e) { again(1.0 / 60) }
                        let slide = animations.scrolled.slide
                        (inner.t, inner.viewport) = (clipped.scrolled(e.scrollOffset, slid: slide), c.place)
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
                if let border = plainBorder { c.fill(bounds, radii, nil, border: border.width, borderInk: border.ink) } else { finishSurface?() }
                if scrolls { scroller(e, c) }
                return
            }
            drawChildren(e, look, c, bounds, radii, visible)
        }
        if let border = plainBorder { c.fill(bounds, radii, nil, border: border.width, borderInk: border.ink) } else { finishSurface?() }
    }

    private func particleOverlay(_ e: Element, _ c: Canvas, _ bounds: CGRect) {
        let id = ObjectIdentifier(e)
        let overlay: ParticleOverlay
        if let kept = particleOverlays[id], kept.owner === e {
            overlay = kept
        } else {
            overlay = ParticleOverlay(e)
            particleOverlays[id] = overlay
        }
        overlay.turn = turn
        guard case let .record(fields) = e.style.particles, fields["style"]?.text == "spoiler" else {
            overlay.dust = nil
            let emitter = overlay.particles ?? Particles()
            overlay.particles = emitter
            particles(e, c, bounds, emitter)
            return
        }
        overlay.particles = nil
        let dust = overlay.dust ?? MediaDust()
        overlay.dust = dust
        let opacity = dust.update(revealed: fields["revealed"]?.isTruthy == true, at: time)
        if dust.fading { again(1.0 / 60) }
        guard opacity > 0 else { return }
        let stationary = fields["stationary"]?.isTruthy == true
        let holes = stationary ? [] : dustHoles(e)
        let ink = Ink(1, 1, 1).faded(opacity)
        var specks = Specks(c, ink, within: Area(MediaDust.area(bounds, stationary: stationary)))
        dust.draw(bounds, stationary: stationary, time: dustClock.now, limit: dustLimit, holes: holes) { specks.add(x: $0, y: $1, side: $2, $3) }
        specks.paint()
        if active { again(Dust.frame) }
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

    private static func background(of e: Element?) -> (element: Element, color: ColorRef)? {
        var node = e
        while let x = node {
            if let color = x.style.background { return (x, color) }
            node = x.parent
        }
        return nil
    }

    private func card(_ reorder: Reorder) -> (rect: CGRect, radii: Radii)? {
        var node: Element? = reorder.container
        while let x = node {
            if x.style.clip, x.style.cornerRadius > 0 {
                guard let back = Self.content(reorder.container, bodies).inverse else { return nil }
                return (Self.window(x, bodies).then(back).bounds(CGRect(origin: .zero, size: x.frame.size)), Radii(x.style, x.frame.size))
            }
            node = x.parent
        }
        return nil
    }

    private func gap(_ reorder: Reorder, _ canvas: Canvas) {
        if reorder.isMoving(at: time) { again(0) }
        guard reorder.hasPlate, let own = Self.background(of: reorder.container) else { return }
        let shift = reorder.gapSlide(at: time), slot = reorder.slot.offsetBy(dx: shift.x, dy: shift.y)
        let ink = palette.ink(Self.background(of: own.element.parent)?.color ?? .token("background"), "background")
        guard let card = card(reorder) else { return canvas.fill(slot, ink) }
        canvas.clipping(card.rect, card.radii) { $0.fill(slot, ink) }
    }

    private func lift(_ reorder: Reorder, _ canvas: Canvas) {
        let slot = reorder.slot, at = reorder.position(at: time)
        var canvas = canvas
        canvas.clips = []
        canvas.t = Affine.translation(Double(at.x - slot.minX), Double(at.y - slot.minY)).then(canvas.t)
        func body(_ canvas: Canvas) {
            if reorder.hasPlate { canvas.fill(slot, palette.ink(Self.background(of: reorder.container)?.color ?? .token("background"), "background")) }
            hidesDividers = true
            drawChildren(reorder.row, canvas, Area(window))
            hidesDividers = false
        }
        canvas.clipping(slot, Radii()) { inner in
            if reorder.hasPlate, let card = card(reorder) { inner.clipping(card.rect, card.radii, body) } else { body(inner) }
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

    private func animated(_ e: Element, deferringWake: Bool) -> (look: Moving?, wakesUnlessCulled: Bool) {
        animations.follow(e)
        guard animations.covers(e), !isFixture || e.style.scrub != nil else { return (nil, false) }
        let rest = rest(of: e), known = animations.known(e)
        if animations.rests(known, rest) { return (nil, false) }
        let shown = animations.shown(e, known, rest, palette: palette, reduced: reducesMotion) { model(e) }
        guard shown.running || e.style.scrub != nil || shown.look.revealMask != nil || shown.look.rectMask != nil || shown.look.reveal != nil else {
            animations.settle(e, rest)
            return (nil, false)
        }
        animations.play(e, rest, opacity: shown.look.opacity)
        if shown.running, !animations.stands(e) {
            if deferringWake, animations.canSleepWhenCulled(e) { return (shown.look, true) }
            again(1.0 / 60)
        }
        return (shown.look, false)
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
        animations.holdsStill = { [weak session] in session?.holdsRowContent($0) == true }
        session.runtime.willChange = { [weak self] in self?.record($0) }
        session.onAnimatedUpdate = { [weak self] update in
            guard let self else { return }
            for place in update.places where wasShown(place.element) { animations.leave(place.element, place.element.layerFrame(in: place.frame)) }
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
        e.renderObject != nil && sequence(first: e, next: \.parent).allSatisfy { ($0.renderObject as? Look)?.hidden != true }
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
        look.shadow == nil && (e.roundsLayer || e.style.corners != .null) ? radii : Radii()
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
        case .textField: return Tone(color: s.background, ink: nativeControls.contains(.textField) ? palette.ink(s.background) : palette.ink(s.background, "surface"))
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
        #if os(Android)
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
        let wallpaper = shader == nil && look == nil ? Wallpaper(s.gradient, palette) : nil
        let shimmer = shader == nil && look == nil ? Shimmer(s.gradient, palette, bounds.size) : nil
        let filled = gradient == nil && shader == nil && wallpaper == nil
        var ink = filled && !spaced ? (shown?.fill ?? fill(e)).ink : nil
        if let under = liftedBackdrop(e), (ink?.a ?? 0) < 1 {
            c.fill(bounds, radii, under)
            ink = nil
            again(1.0 / 60)
        }
        let backdrop = e.kind == .segments ? e.glassBackdrop : s.desktopBackdrop, isFlat = look == nil && !(e.kind == .segments && glassSegments(e) != nil), baked = isFlat && GlassLook.isBaked(backdrop)
        if baked {
            if let ink, !hasStencil { c.fill(bounds, radii, ink) }
            BakedGlass(backdrop, palette, corner: Double(s.cornerRadius), size: bounds.size).paint(c, bounds)
        } else if s.backdrop != .null, isFlat {
            blurred = Backdrop(s.backdrop, palette).map { backdrop in
                if c.isFlat, c.place.isStraight { needsWindow = true }
                return c.backdrop(backdrop, bounds, radii)
            } ?? false
            if !blurred, backdrop != .null { surface(backdrop, c, bounds, radii) }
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
            shimmer.paint(c, bounds, radii, at: isFixture ? nil : time - animations.lag)
            if !isFixture, let next = shimmer.nextFrame(at: time - animations.lag), !c.t.area(bounds).shared(visible).isEmpty { again(next) }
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

    private var moveBackdrop: Ink? { palette.ink(followed?.hostRules.moveBackdrop.map(ColorRef.token)) }

    private func liftedBackdrop(_ e: Element) -> Ink? { rowMoves.isLifted(e) && animations.slides(e) ? moveBackdrop : nil }

    static func borderIntervals(_ pattern: [Double]) -> [Double]? {
        guard pattern.contains(0) else { return pattern }
        var intervals: [Double] = []
        for _ in 0..<(pattern.count.isMultiple(of: 2) ? 1 : 2) {
            for length in pattern {
                if intervals.count >= 2, intervals.last == 0 {
                    intervals.removeLast()
                    intervals[intervals.count - 1] += length
                } else {
                    intervals.append(length)
                }
            }
        }
        if intervals.count == 2 {
            if intervals[1] == 0 { return [] }
            if intervals[0] == 0 { return nil }
        }
        return intervals
    }

    private static func mixesFill(_ style: ElementStyle) -> Bool {
        guard style.shader == .null else { return false }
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
        var inks = shown?.gradientColors ?? items.map { palette.ink(ColorRef($0), "clear") }
        if inks.count == 1 { inks.append(inks[0]) }
        var places = shown?.gradientStops ?? (g["stops"] ?? g["locations"])?.asList?.compactMap(\.asDouble) ?? []
        if places.count != inks.count { places = inks.indices.map { Double($0) / Double(inks.count - 1) } }
        #if !os(Android)
        if g["type"]?.asString == "conic" {
            func unit(_ name: String) -> CGPoint? {
                guard let xy = g[name]?.asList, xy.count == 2, let x = xy[0].asDouble, let y = xy[1].asDouble,
                      Float(x).isFinite, Float(y).isFinite else { return nil }
                return CGPoint(x: x, y: y)
            }
            let center = unit("center") ?? unit("start") ?? CGPoint(x: 0.5, y: 0.5)
            let angle: Double
            if shown?.gradientAngle == nil, g["startAngle"] == nil, let end = unit("end") {
                angle = atan2(Double(end.y - center.y), Double(end.x - center.x))
            } else {
                let a = shown?.gradientAngle ?? g["startAngle"]?.asDouble ?? 0
                angle = a.isFinite && a.truncatingRemainder(dividingBy: 2 * .pi) != 0 ? atan2(sin(a), cos(a)) : 0
            }
            return Gradient(stops: zip(places, inks).map { ($0, $1) }, angle: angle, conic: center)
        }
        #else
        for i in inks.indices where inks.count > 2 && inks[i].a == 0 && g["type"]?.asString != "radial" {
            let near = inks.indices.contains(i - 1) && inks[i - 1].a > 0 ? inks[i - 1] : inks.indices.contains(i + 1) ? inks[i + 1] : inks[i]
            inks[i] = near.opaque(0)
        }
        #endif
        func point(_ name: String) -> CGPoint? {
            guard let xy = g[name]?.asList, xy.count == 2, let x = xy[0].asDouble, let y = xy[1].asDouble else { return nil }
            return CGPoint(x: x * Double(bounds.width), y: y * Double(bounds.height))
        }
        let w = Double(bounds.width), h = Double(bounds.height)
        if g["type"]?.asString == "radial" {
            let center = point("start") ?? CGPoint(x: w / 2, y: h / 2), end = point("end") ?? CGPoint(x: w, y: h)
            return Gradient(stops: zip(places, inks).map { ($0, $1) }, angle: 0, radial: (center, CGSize(width: abs(end.x - center.x), height: abs(end.y - center.y))))
        }
        var from = point("start"), to = point("end")
        if from == nil || to == nil {
            let angle = (g["angle"]?.asDouble ?? 90) * .pi / 180
            from = CGPoint(x: (0.5 - cos(angle) / 2) * w, y: (0.5 - sin(angle) / 2) * h)
            to = CGPoint(x: (0.5 + cos(angle) / 2) * w, y: (0.5 + sin(angle) / 2) * h)
        }
        guard let from, let to else { return nil }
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

    private func content(_ e: Element, _ look: Look, _ c: Canvas, _ bounds: CGRect, _ padding: Insets, _ radii: Radii, _ visible: Area, _ shown: Moving?, blurred: Bool) {
        let s = e.style
        let inner = Self.inner(CGRect(origin: .zero, size: bounds.size), padding)
        switch e.kind {
        case .text:
            defer { paintFound(e, c) }
            guard let letters = shown?.letters else { return text(e, look, c, inner, visible) }
            draw(letters, e, ink: s.counter.isEmpty ? state(of: e)?.tint : nil, c, inner)
        case .image:
            let imageRadii = s.clip || (LoomImagePlacement(s.contentMode) ?? .fit).clips ? radii : Radii()
            asking(e, look, shown: bounds.size) { picture(e, look, c, inner, imageRadii, blur: shown?.blur ?? look.blur) }
            flights?.cover(e, c, inner, imageRadii, in: self)
            if !s.checkmark.isEmpty { checkmark(e, look, c, inner, turn: turn) }
        case .svg:
            if let vector = s.vector {
                let stroke = VectorStroke(LoomStrokeOverride(s), trim: shown?.pathStroke, dashPhase: shown?.dashPhase, lineWidth: shown?.strokeWidth, unit: c.t.magnitude)
                c.vector(vector, inner, current: palette.ink(foreground(e), "text"), tint: palette.ink(s.tint), stroke: stroke, clipToFrame: true)
            }
        case .media:
            if let layer = layers[ObjectIdentifier(e)] { return layer.parts.forEach { $0.draw(on: c, at: bounds.origin, time: time) } }
            asking(e, look, shown: bounds.size) { media(e, c, inner, radii) }
        case .divider: divider(e, c, inner, shown?.dividerInk)
        case .toggle: toggle(e, look, c, inner)
        case .segments: if !drawGlassSegments(e, c) { segments(e, c, blurred: blurred) }
        case .slider where SeekBar.isLinear(e): linear(e, look, c, bounds, visible)
        case .slider: slider(e, c, e.style.vertical ? bounds : inner)
        case .stepSlider: steps(e, c)
        case .progress: progress(e, c, inner)
        case .spinner, .infiniteProgress: spinner(e, c, inner)
        case .radialProgress: radial(e, c, bounds)
        case .pieChart: pieChart(e, c, bounds)
        case .fireTimer: fireTimer(e, c, bounds, sendsEvents: !drawsGone && !isBetweenFrames)
        case .textField, .searchField: input(e, c, bounds)
        case .tokenField:
            tokens(e, c, bounds) { input(e, $0, bounds) }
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
        if particles.update(e, palette, time, in: bounds.size, limit: dustLimit, active: active || glass.keyWindow(), seen: seen, turn: turn) { again(Particles.frame) }
        if particles.isSprite {
            guard seen else { return }
            c.clipping(bounds, Radii()) { drawParticles(e, $0, particles) }
        } else {
            drawParticles(e, c, particles)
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

    private func drawSelection(_ e: Element, _ c: Canvas) {
        guard let selection, selection.element === e else { return }
        let ink = glass.keyWindow() ? selectionInk?(e) ?? palette.colors["selection"] ?? palette.ink(.token("accent"), "accent").faded(0.3) : Ink(rgb: 0xaaaaaa)
        let rects = type.selectable(e).selectionRects(selection.range)
        if let height = rects.map(\.height).min() { c.fill(selection: rects, radius: Double(LoomSelectionShapeModel.radius(lineHeight: height)), ink) }
    }

    private func text(_ e: Element, _ look: Look, _ c: Canvas, _ inner: CGRect, _ visible: Area) {
        #if os(Linux) || os(Windows)
        if let scene = inkScene, !e.style.id.isEmpty, let label = scene.labels[e.style.id] {
            let color = scene.theme.color(e.effectiveForeground, default: "text")
            guard let layout = LabelShaper.pictureLayout(label.replacingForeground(color), using: type.shaper) else { return }
            let text = HostedText(layout, generation: 0, palette: palette)
            return draw(text, at: .zero, ink: palette.ink(e.effectiveForeground, "text"), c)
        }
        #endif
        if let hosted = type.hosted(e) {
            drawSelection(e, c)
            return draw(hosted, e, c, inner)
        }
        let s = e.style, text = look.text(e, type, width: inner.width, ink: s.counter.isEmpty ? state(of: e)?.tint : nil, isGone: drawsGone), content = text.content, block = text.block
        let dy = max(0, Double((inner.height - block.size.height) / 2).rounded())
        let y = Double(inner.minY) + dy, x = Double(inner.minX)
        drawSelection(e, c)
        let placed = Typesetter.Placed(content: content, block: block, align: s.textAlign, width: Double(inner.width), origin: CGPoint(x: x, y: y))
        if let path = look.path {
            let run = look.pathText ?? TextAlongPath()
            look.pathText = run
            if run.draw(placed, along: path, in: CGRect(origin: .zero, size: e.frame.size), c, visible, at: animations.clock(e, at: time + animations.lag), lag: animations.lag,
                        turn: turn, moves: active && !isFixture && !reducesMotion) {
                if run.isMoving, !animations.stands(e) { again(1.0 / 60) }
                return
            }
        }
        if s.roll != .null || look.roll != nil, rolls(placed, e, look, c) { return }
        if physicsLetters?(e, placed, c, visible) == true { return }
        guard let shown = look.changes else { return draw(placed, e, c) }
        if shown.show(placed, e, type, turn: turn, reducesMotion: reducesMotion, moves: animations.moves(e), splits: s.glyphRange.isNull && selection?.element !== e, at: time) { contentSteps += 1 }
        if let roll = shown.roll, s.glyphRange.isNull {
            c.backgrounds(of: placed)
            for glyph in roll.glyphs(at: time) where glyph.pose.opacity > 0 { draw(glyph, of: placed, c) }
        } else if let morph = shown.morph {
            for step in morph.letters.steps(at: time) {
                draw(step, of: step.isNew ? morph.letters.new : morph.letters.old, in: step.isNew ? placed : morph.old, e, c, visible)
            }
        } else if let stream = shown.stream {
            draw(stream, placed, e, shown.frame, c)
        } else if let swap = shown.swap {
            for (old, pose) in swap.leaving(at: time) {
                draw(old.placed, e, c.moved(Double(old.origin.x - shown.frame.minX), Double(old.origin.y - shown.frame.minY) + pose.offset * Double(e.frame.height), opacity: pose.opacity))
            }
            let pose = swap.entering(at: time)
            if pose.opacity > 0 { draw(placed, e, c.moved(0, pose.offset * Double(e.frame.height), opacity: pose.opacity)) }
        } else {
            return draw(placed, e, c)
        }
        contentSteps += 1
        again(1.0 / 60)
    }

    func draw(_ glyph: LoomCounterRoll.Glyph, of placed: Typesetter.Placed, _ c: Canvas) {
        guard var span = placed.content.spans.first, let baseline = placed.block.baselines.first else { return }
        span.text = glyph.text
        let block = type.block(Typesetter.Key(spans: [span], width: .infinity, limit: 1, lineHeight: placed.content.lineHeight, secret: placed.content.secret))
        let left = Double(placed.origin.x) + placed.block.lead(0, width: placed.width, align: placed.align) + glyph.x
        let x = left + glyph.advance / 2, y = Double(placed.origin.y) + baseline - span.face.size * Self.capHeight / 2
        let pose = LoomContentPose(offset: glyph.pose.offset * (placed.block.ascent + placed.block.descent), scale: glyph.pose.scale, opacity: glyph.pose.opacity)
        let c = c.posed(pose, around: CGPoint(x: x, y: y))
        drawText(block, c, x: left, y: Double(placed.origin.y) + baseline - (block.baselines.first ?? baseline), width: glyph.advance, align: .start, tint: placed.content.tint)
    }

    private func draw(_ step: LoomTextMorph.Step, of text: LoomTextMorph.Text, in placed: Typesetter.Placed, _ e: Element, _ c: Canvas, _ visible: Area) {
        let center = text.center(of: step.letter), x = Double(center.x), y = Double(center.y)
        var c = c.moved(step.pose.x, step.pose.y, opacity: step.pose.opacity)
        guard placed.drawsLetters else {
            let band = c.points(c.pixels(c.t.area(text.frame(of: step.letter))))
            if band.touches(visible) { c.clipped(to: band) { draw(placed, e, $0, lines: placed.block.lines(around: text.letters[step.letter].bytes)) } }
            return
        }
        c.t = Affine.translation(-x, -y).then(.scale(step.pose.scale, step.pose.scale)).then(.translation(x, y)).then(c.t)
        c.textPiece(type.piece(text.letters[step.letter], of: placed.block), of: placed)
    }

    func drawText(_ block: TextBlock, _ c: Canvas, x: Double, y: Double, width: Double, align: Align, tint: Ink?, lines: Range<Int>? = nil) {
        c.struckText(block, x: x, y: y, width: width, align: align, tint: tint, lines: lines)
    }

    private static let capHeight = 0.7

    func draw(_ placed: Typesetter.Placed, _ e: Element, _ c: Canvas, lines: Range<Int>? = nil, roll: (digits: TextRoll, progress: Double)? = nil) {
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
        drawAttachments(placed, on: c) { name, c, rect in
            let face = face(e, name)
            if isFixture, art == nil, images.art(face.name) == nil { return }
            image(e, face, c, rect, Radii())
        }
    }

    func draw(_ placed: Typesetter.Placed, at origin: CGPoint, current: Ink, on c: Canvas) {
        let placed = Typesetter.Placed(content: placed.content, block: placed.block, align: placed.align, width: placed.width, origin: origin)
        c.backgrounds(of: placed)
        drawText(placed.block, c, x: Double(origin.x), y: Double(origin.y), width: placed.width, align: placed.align, tint: placed.content.tint)
        drawAttachments(placed, on: c) { name, c, rect in
            guard !name.isEmpty, rect.width > 0, rect.height > 0 else { return }
            draw(name, c, rect, Radii(), mode: "fit", current: current, tint: images.takesInk(name) ? current : nil)
        }
    }

    private func drawAttachments(_ placed: Typesetter.Placed, on c: Canvas, picture: (String, Canvas, CGRect) -> Void) {
        let block = placed.block, x = placed.origin.x, y = placed.origin.y
        block.forEachImageRect(placed.content.marks, origin: { line in
            CGPoint(x: block.lead(line, width: placed.width, align: placed.align), y: 0)
        }) { name, rect, mark in
            if mark.isEmoji { return picture(name, c.forInlineImage(mark), rect.offsetBy(dx: x, dy: y)) }
            let height: Double = mark.height ?? min(rect.width, rect.height * 1.25)
            picture(name, c.forInlineImage(mark), CGRect(x: x + rect.minX, y: y + rect.midY - height / 2, width: rect.width, height: height))
        }
    }

    private func dust(_ e: Element, _ c: Canvas, _ placed: Typesetter.Placed) {
        let hidden = placed.content.marks.filter { $0.spoiler && $0.shown < 1 }
        guard let shown = hidden.first?.shown else { return }
        spoil()
        let rects = hidden.flatMap { placed.rects($0.start..<$0.end, for: .spoiler) }
        Dust(rects, on: c, in: window).paint(c, palette.ink(foreground(e), "text").faded(1 - shown), time: dustClock.now)
        if shown > 0 { again(1.0 / 60) } else if active { again(Dust.frame) }
    }

    func cover(_ rects: [CGRect], _ c: Canvas, _ ink: Ink) {
        guard !rects.isEmpty else { return }
        spoil()
        Dust(rects, on: c, in: window).paint(c, ink, time: dustClock.now)
        if active { again(Dust.frame) }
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
        if shown.show(next, e, images, turn: turn, at: time) { contentSteps += 1 }
        if shown.face != next { spoil() }
        guard let swap = shown.fade else { return paint(shown.face ?? next, on: c) }
        for (old, pose) in swap.leaving(at: time) { paint(old, on: c.moved(0, 0, opacity: pose.opacity), leaves: true) }
        let entering = swap.entering(at: time).opacity
        if entering > 0 { paint(shown.face ?? next, on: c.moved(0, 0, opacity: entering)) }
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

    func draw(_ name: String, _ c: Canvas, _ rect: CGRect, _ radii: Radii, mode: String, current: Ink, tint: Ink?, blur: Double = 0, gray: Bool = false, sampling: LoomImageSampling = .linear, first: FirstPicture.Request? = nil, symbol: () -> Bool = { false }) {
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
                if let base = icon.base {
                    let k = placed.width / CGFloat(base.side), plate = placed.insetBy(dx: k * CGFloat(base.inset), dy: k * CGFloat(base.inset))
                    let radius = base.shape == "circle" ? Double(plate.width) / 2 : base.shape == "round" ? Double(k) * 5 : 0
                    c.fill(plate, Radii(radius), palette.ink(base.color).map(ink))
                    placed = CGRect(x: placed.midX - vector.size.width * k / 2, y: placed.midY - vector.size.height * k / 2, width: vector.size.width * k, height: vector.size.height * k)
                }
                if icon.flip == true || icon.mirror == true {
                    let x = Double(placed.midX), y = Double(placed.midY)
                    c.t = Affine.translation(-x, -y).then(.scale(icon.mirror == true ? -1 : 1, icon.flip == true ? -1 : 1)).then(.translation(x, y)).then(c.t)
                }
                c.vector(vector, placed, current: ink(current), tint: tint ?? icon.tint.map { ink(palette.ink($0, "text")) })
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
            if sliced || soft { recordPicture(id) }
            if sliced, size.width > 0 {
                c.clipping(rect, radii) { c in parts.forEach { _ = c.image(id, $0.target, picture: $0.picture, Radii(), time: time, tint: tint) } }
            } else if !soft, !c.image(recorded(sampled(id, sampling, c, parts[0].picture)), parts[0].target, picture: parts[0].picture, radii, time: time, tint: tint) {
                placeholder(name, c, rect, radii)
            }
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
        guard case let .viewport(attached) = placement else { return placement.parts(of: size, in: rect) }
        guard let scroll = c.viewport?.inverse else { return [(rect, rect)] }
        let box = c.place.then(scroll).bounds(rect), x = rect.width / box.width, y = rect.height / box.height
        guard box.width > 0, box.height > 0 else { return [(rect, rect)] }
        return [(rect, CGRect(x: rect.minX - (box.minX - attached.minX) * x, y: rect.minY - (box.minY - attached.minY) * y, width: attached.width * x, height: attached.height * y))]
    }

    func stencil(_ id: UInt32, _ size: CGSize, _ mode: String, _ c: Canvas, _ rect: CGRect, _ ink: Ink) {
        for (target, picture) in (LoomImagePlacement(mode) ?? .fit).parts(of: size, in: rect) {
            _ = c.image(id, target, picture: picture, Radii(), time: time, tint: ink)
        }
    }

    private static let pairs: [(UInt32, UInt32)] = [(0xff885e, 0xff516a), (0xffcd6a, 0xffa85c), (0x82b1ff, 0x665fff), (0xa0de7e, 0x54cb68), (0x53edd6, 0x28c9b7), (0x72d5fd, 0x2a9ef1), (0xe0a2f3, 0xd669ed)]

    private enum Stand {
        case empty
        case track
        case person(Gradient, initials: String)

        init(_ name: String) {
            guard name.contains("avatar") || name.contains("photo") || name.contains("peer") else {
                self = name.hasPrefix("icon.") ? .empty : .track
                return
            }
            let hash = name.unicodeScalars.reduce(UInt32(7)) { ($0 &* 31) &+ $1.value }
            let pair = Painter.pairs[Int(hash % UInt32(Painter.pairs.count))]
            let gradient = Gradient(stops: [(0, Ink(rgb: pair.0)), (1, Ink(rgb: pair.1))], angle: 180)
            guard let mark = name.firstIndex(of: ":"), name.hasPrefix("avatar") else {
                self = .person(gradient, initials: "")
                return
            }
            self = .person(gradient, initials: name[name.index(after: mark)...].split(separator: " ").prefix(2).compactMap(\.first).map(String.init).joined().uppercased())
        }
    }

    private func stand(_ name: String) -> Stand {
        if let known = stands[name] { return known }
        if name.hasPrefix(LoomFlightRecord.ghostPrefix) { return .empty }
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
        guard !isFixture else { return }
        switch stand(name) {
        case .empty: break
        case .track: c.fill(rect, radii, palette.ink(.token("track"), "track").faded(0.6))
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
        !Self.window(e, bodies).area(CGRect(origin: .zero, size: e.frame.size)).touches(Area(CGRect(origin: .zero, size: screen)), within: 60)
    }

    func hosted(_ name: String, _ c: Canvas, _ rect: CGRect, _ radii: Radii, mode: String, tint: Ink?, first: FirstPicture.Request? = nil) -> Bool {
        let asked = restingSize ?? rect.size, flying = flights?.picture(named: name) ?? swipes.picture(named: name).map { HostPicture(id: $0) }
        let picture = flying ?? images.host?(name, asked), held = flying == nil ? first?.picture(picture, turn: turn) : nil
        guard let shown = held ?? picture else {
            let pending = images.hostHandles(name)
            recording?.pictures.append(RowRecording.Picture(id: 0, stamp: 0, hosted: (name, asked), isPending: pending))
            return pending
        }
        let id = shown.id
        recordPicture(id, hosted: (name, asked), isHeld: held != nil)
        let size = shown.size
        if size.width > 0 { _ = c.image(id, rect, picture: (LoomImagePlacement(mode) ?? .fit).rect(of: size, in: rect), radii, time: time, tint: tint) }
        if let next = picture?.next { expect(next) }
        return true
    }

    func media(_ name: String, _ c: Canvas, _ rect: CGRect, _ radii: Radii, mode: String = "fit", tint: Ink? = nil) {
        guard let resolved = mediaPicture(name, c, rect, radii, mode: mode, tint: tint)?.name else { return }
        draw(resolved, c, rect, radii, mode: mode, current: palette.ink(.token("text"), "text"), tint: tint)
    }

    private func mediaPicture(_ name: String, _ c: Canvas, _ rect: CGRect, _ radii: Radii, mode: String, tint: Ink?, useRegistry: Bool = false, isFilled: Bool = false) -> (name: String, id: UInt32, registered: (image: LoomLottieImage, revision: Int)?)? {
        if art != nil { spoil() }
        if art?(name, c, rect) == true || hosted(name, c, rect, radii, mode: mode, tint: tint) { return nil }
        let source = mediaPlayers.source(name)
        if useRegistry, let source, source.isData, source.kind == "lottie" {
            if let registered = images.registeredPicture(source) { return (name, registered.image.id, registered) }
        } else {
            if let id = images.picture(name) { return (name, id, nil) }
            if let identity = source?.identity, let id = images.picture(identity) { return (identity, id, nil) }
        }
        if name.hasPrefix("chat-reaction-emoji:") {
            let block = type.line(String(name.dropFirst(20)), Face(family: Palette.system, size: Double(rect.height) * 0.86, weight: 400), Ink(0, 0, 0))
            c.text(block, x: Double(rect.midX) - Double(block.size.width) / 2, y: Double(rect.midY) - Double(block.size.height) / 2, width: Double(block.size.width), align: .start)
            return nil
        }
        if isFilled {
            spoil()
            return nil
        }
        Log.missing("media", name)
        placeholder(name, c, rect, radii)
        return nil
    }

    private func media(_ e: Element, _ c: Canvas, _ rect: CGRect, _ radii: Radii) {
        let name = Self.source(e)
        let mode = e.style.contentMode.isEmpty ? "fill" : e.style.contentMode
        if embed != nil { spoil() }
        if embed?(name, e, c, rect, radii) == true { return }
        let tint = palette.ink(e.style.tint) ?? (mediaPlayers.source(name)?.flags.contains("tint") == true ? palette.ink(e.style.foreground) : nil)
        guard let resolved = mediaPicture(name, c, rect, radii, mode: mode, tint: tint, useRegistry: true, isFilled: hostsContent?(e) == true) else {
            return
        }
        spoil()
        let id = resolved.id, registered = resolved.registered
        let size = CGSize(width: Double(loom_image_width(id)), height: Double(loom_image_height(id))), played = mediaPlayers.show(e, name, id, revision: registered?.revision, isGone: drawsGone, at: time)
        let picture = (LoomImagePlacement(mode) ?? .fill).rect(of: size, in: rect)
        if !c.image(sampled(id, LoomImageSampling(e.style.sampling), c, picture, registered: registered?.image), rect, picture: picture, radii, time: played?.time ?? time, tint: tint) {
            placeholder(name, c, rect, radii)
        }
        if played?.moves ?? (loom_image_duration(id) > 0 && loom_image_frame_count(id) > 1) { pace(1.0 / 60) }
    }

    private func divider(_ e: Element, _ c: Canvas, _ slot: CGRect, _ animated: Ink?) {
        let ink = animated ?? palette.ink(e.style.foreground ?? e.style.background, "separator")
        c.fill(LoomInterfaceScale(percent: 100, backing: c.scale).divider(slot, slot: slot.size, vertical: e.isInRow), ink)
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
        slide.update(e, on: on, held: toggleDrag?.element === e && !disabled, offset: Double(drag?.offset ?? 0), turn: turn, at: time, still: reducesMotion || PressFades.areInstant)
        if slide.isMoving { again(1.0 / 60) }
        let place = CGFloat(slide.place), lift = CGFloat(slide.lift)
        let track = CGRect(x: bounds.midX - 22 * k, y: bounds.midY - 10 * k, width: 44 * k, height: 20 * k)
        let ink = disabled ? palette.ink(e.style.disabledTint, "disabledTrack")
            : palette.ink(e.style.offTint, "toggleOff").mixed(palette.ink(e.style.tint, "accent").switchTrack, min(1, max(0, slide.place)))
        c.fill(track, Radii(Double(track.height) / 2), ink)
        let knob = CGRect(x: track.minX + (2 + 14 * place - 7 * lift) * k + CGFloat(slide.offset), y: track.minY + (2 - 4 * lift) * k, width: (26 + 14 * lift) * k, height: (16 + 8 * lift) * k)
        var c = c
        if let lens = liveLens(e), drawLens(lens, e, c, around: CGPoint(x: knob.midX, y: knob.midY)) {
            if lens.lifted { return }
            c.alpha *= 1 - slide.lift
        }
        let solid = disabled ? 0.6 : 1
        c.shadow(knob, radius: Double(knob.height) / 2, dx: 0, dy: 0.5, blur: 0.5, Ink(0, 0, 0, 0.12 * solid))
        c.fill(knob, Radii(Double(knob.height) / 2), Ink(1, 1, 1, solid))
    }

    private static func fraction(_ e: Element) -> CGFloat {
        let s = e.style
        let low = s.minValue, high = s.maxValue
        guard high > low else { return CGFloat(max(0, min(1, s.progress ?? s.value))) }
        return CGFloat(max(0, min(1, ((s.progress ?? s.value) - low) / (high - low))))
    }

    private func progress(_ e: Element, _ c: Canvas, _ rect: CGRect) {
        let radii = Radii(Double(rect.height) / 2)
        c.fill(rect, radii, palette.ink(e.style.background, "track"))
        c.fill(CGRect(x: rect.minX, y: rect.minY, width: rect.width * Self.fraction(e), height: rect.height), radii, palette.ink(e.style.tint ?? e.style.foreground, "accent"))
    }

    static func progressArc(_ e: Element, side: Double) -> (radius: Double, width: Double, sweep: Double) {
        let s = e.style
        let width = s.lineWidth.map { Double($0) } ?? max(1.6, 2.25 * side / 50)
        let inset = Double(s.inset) + (s.lineWidth == nil ? 5 : 0)
        let fraction = max(0, min(1, s.progress ?? 0.8))
        return (max(0, side - width - inset) / 2, width, 2 * .pi * fraction)
    }

    private func spinner(_ e: Element, _ c: Canvas, _ rect: CGRect) {
        if e.kind == .spinner {
            spinnerFins(c, rect, palette.ink(DesktopSpinner.colorRef(e), "text"))
            return
        }
        let arc = Self.progressArc(e, side: Double(min(rect.width, rect.height)))
        guard arc.radius > 0, arc.width > 0, arc.sweep > 0 else { return }
        spin(c, rect, radius: arc.radius, width: arc.width, sweep: arc.sweep, palette.ink(e.style.foreground ?? e.style.tint, "accent"))
    }

    func spin(_ c: Canvas, _ rect: CGRect, radius: Double, width: Double, sweep: Double, _ ink: Ink) {
        let from = (time - animations.lag).truncatingRemainder(dividingBy: 1) * 2 * .pi
        c.arc(CGPoint(x: rect.midX, y: rect.midY), radius, from, from + sweep, width: width, ink)
        if sweep < 2 * .pi { again(1.0 / 60) }
    }

    private func input(_ e: Element, _ c: Canvas, _ bounds: CGRect) {
        let active = field?.element === e ? field : nil
        let drop = textDrag?.target.flatMap { $0.field.element === e ? $0 : nil }
        let layout = FieldLayout(e, type, field: active ?? (e.kind == .searchField ? nil : drop?.field), texts: texts)
        var c = c
        if let search = layout.search {
            let shift = self.search(e, search, layout.block, c)
            c.t = Affine.translation(shift, 0).then(c.t)
        }
        c.clipping(layout.clip, Radii()) { inner in
            if let edit = active?.edit {
                for rect in layout.rects(edit.selection) { inner.fill(rect, palette.ink(.token("accent"), "accent").faded(0.3)) }
            }
            let dots = layout.dots
            for dot in dots { inner.fill(dot, Radii(Double(dot.width) / 2), Field.ink(e, palette)) }
            if dots.isEmpty, layout.search?.model.hasText != false { inner.text(layout.block, x: layout.left + layout.hang, y: layout.top, width: Double(layout.area.width), align: layout.align) }
            #if os(Linux) || os(Windows)
            spelling(active, e, layout, inner)
            #endif
            if let spot = drop?.spot { inner.fill(layout.caret(spot.offset, at: spot), palette.ink(e.style.caretColor, "accent")) }
            guard let active else { return }
            let edit = active.edit, phase = max(0, time - active.since)
            for rect in layout.rects(edit.marked ?? 0..<0) {
                inner.fill(CGRect(x: rect.minX, y: rect.maxY - 1, width: rect.width, height: 1), palette.ink(foreground(e), "text"))
            }
            guard edit.selection.isEmpty, drop == nil else { return }
            if phase.truncatingRemainder(dividingBy: 1) < 0.5 { inner.fill(layout.caret(edit.caret), palette.ink(e.style.caretColor, "accent")) }
            again(0.5 - phase.truncatingRemainder(dividingBy: 0.5) + 0.01)
        }
    }

    static func scrollIndicator(_ e: Element) -> CGRect? { ScrollBar.Track(e)?.knob }

    func indicator(_ e: Element) -> Double {
        if bar.shown === e { return 1 }
        guard let scrolled, scrolled.element === e else { return 0 }
        return max(0, min(1, (1.2 - (time - scrolled.at)) / 0.3))
    }

    private func scroller(_ e: Element, _ c: Canvas) {
        let strength = indicator(e)
        guard strength > 0, var knob = Self.scrollIndicator(e) else { return }
        let ink = palette.ink(.token("text"), "text").faded(0.35 * strength)
        if bar.shown === e {
            knob = CGRect(x: knob.minX - 2, y: knob.minY, width: knob.width + 2, height: knob.height)
        } else if let scrolled {
            let age = time - scrolled.at
            again(age < 0.9 ? 0.9 - age : 1.0 / 60)
        }
        c.fill(knob, Radii(Double(knob.width) / 2), ink)
    }
}
