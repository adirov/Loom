import CLoomHost
import Foundation
@_spi(LoomDesktop) import LoomCompiler
import LoomCore
import LoomCoreAnimation
#if !os(Android)
import Loom2D
import Loom3D
import LoomUI
#endif
#if os(Linux) || os(Windows)
import LoomAudio
import LoomSpelling
@_spi(LoomDesktop) import LoomUI
#endif

final class Screen: LoomRuntimeDelegate, LoomFrameDriver {
    struct Fixture {
        let document: Document
        let scenario: Scenario
        let registry: LoomLibraries
        let libraries: (LoomLibraries) -> LoomLibraries
        let prepare: (LoomRuntime) -> Void
        var diagnostics: LoomDiagnostics? = nil
        var profiler: LoomProfiler? = nil
    }

    private var fixture: Fixture?
    private(set) var openedSession: LoomLayoutSession?
    var session: LoomLayoutSession { openedSession ?? open() }
    let scrollActions = ScrollActions()
    let overlayEffects = OverlayEffects()
    private lazy var focusedFieldSlot = document.slot(named: "$focusedField")
    let document: Document
    let options: Options?
    let cache: Cache?
    private let scenario: Scenario?
    private var state: [String: Value]
    private let libraries: LoomLibraries
    private let opensRightToLeft: Bool
    var rightToLeft: Bool { openedSession?.engine.rightToLeft ?? opensRightToLeft }
    let trust: LoomTrust
    var maximumElements = LoomRuntimeLimits.elements
    let clock: Clock
    private let mock: Mock
    let environment: Environment
    let type: Typesetter
    let images: Images
    let painter: Painter
    private var laidOutGlass: GlassBackend?
    var pressingGlass: Element?
    var segmenting: Element?
    var stepping: Element?
    weak var hoveredSegments: Element?
    private var theme: Palette { didSet { themeIdentity = theme.identity } }
    private lazy var themeIdentity = theme.identity
    var keepsTheme = false
    private var chosenTheme: (() throws -> Palette)?
    private(set) var wearsOpenerTheme = false
    private var tokenState: Value?
    private lazy var openingMeta = document.openingMeta(state: state, environment: environment)
    private let shade: String?
    private(set) var background = Ink.clear
    private var updates: [String: Value]
    private(set) var size: CGSize
    private var pointer: CGPoint?
    private let hoverHandler = LoomHoverHandler(keepsElement: true)
    private var cursorChecks = CursorChecks()
    private var shownCursor: UInt32?
    private var drawnPointer: PointerLook?
    private var drawnDue: Double?
    var awaitsFrame = false
    private weak var pressedSpoiler: Element?
    private var pressedLink: (Element, String)?
    private var pressedTextAction: TextAction?
    var hoveredTextAction: TextAction?
    private let drops = LoomDropSession(LoomDropContents(kinds: DropKinds.files))
    private var dropTargets: [Element] { drops.elements }
    var files: [String] {
        get { drops.contents.files }
        set { drops.contents = LoomDropContents(kinds: DropKinds.files, files: newValue) }
    }
    private var pressStart = CGPoint.zero
    private(set) var travel: LoomPressTravel?
    private var pressChecksWindow = false
    private var buttonPressCancelled = false
    private weak var pinched: Element?
    private var pinchedChild: Screen?
    private var pinchPoint = CGPoint.zero
    private var hostIsPinched = false
    var hostPinch: ((CGPoint, Double, Pinch) -> Void)?
    private(set) var pressedAt = CGPoint.zero
    private(set) var menuPoint = CGPoint.zero
    private(set) var menuButton: CGRect?
    static var isWindowActive: () -> Bool = loom_host_active
    #if os(Linux) || os(Windows)
    static var speller: LoomSpellingChecker?
    #endif
    var wasActive = false
    private var pressedPoint = CGPoint.zero
    private var drag: Element?
    private var adjusted: TimeEntry?
    private var scrubbed: (element: Element, action: Int32)?
    private var knobGrab: CGPoint?
    private var scrubHover: (element: Element, value: Double)?
    private var gesture: DragGesture?
    private var pressing: HeldView?
    private var pressedToken: (hit: TokenList.Hit, keepsFocus: Bool)?
    private var passed = false
    private var selecting = false { didSet { if !selecting { cancelDragScroll() } } }
    private var cancelDragScroll: () -> Void = {}
    private var pressedWord: Range<Int>?
    private var pressClicks = 1
    private var hoveredRows = 0
    private var composed: (text: String, session: UInt64)?
    private var selectingText = false
    private var selectionGrew = false
    private var clearing = false
    private var legendPress: ChartLegendPress?
    private var traced = ""
    private var longPress: (() -> Void)?
    let tooltips: Tooltips
    var hostTooltip: (CGPoint) -> AnyObject? = { _ in nil }
    private static var sessions: UInt32 = 0
    var scrollRouter = ScrollRouter()
    var glideOwner: GlideOwner?
    var scrollRoute = LoomScrollRoute()
    var titleWheel = TitleWheel()
    var scrollPoint = CGPoint.zero
    private(set) var scrollModifiers: UInt32 = 0
    var passesThroughNonInteractive = false
    var routesKeys = true
    var routesShortcutKeys = true
    var isAccessibilityHidden = false
    var viewRole: LoomAccessibilityRole?
    var viewLabel: String?
    var isSecret = false
    var dragThreshold = LoomPressTravel.dragThreshold
    var accessHost: () -> (isOutside: Bool, screen: Screen?) = { (false, nil) }
    var takesAccess: (CGPoint) -> Bool = { _ in true }
    var isOutsideAccess: Bool { isAccessibilityHidden || accessHost().isOutside }
    var inputCaptureHint: String?
    var textFieldInset: CGFloat {
        get { type.textFieldInset }
        set { type.textFieldInset = newValue }
    }
    var captureHintStart: Double?
    weak var host: AnyObject?
    var loomCallOrigin: AnyObject { host ?? self }
    var hostedTexts: [String: HostedText] = [:]
    static let hostedTextLimit = 512
    var hostFocus: ((Element?) -> Void)?
    var hostActivation: ((Element) -> Void)?
    var maySelect: (() -> Bool)?
    weak var textHost: ScreenTextHost?
    var offersSelected = true
    var pointerCursor: ((CGPoint) -> String?)?
    #if os(Linux) || os(Windows)
    var selectionRules = LoomSurfaceTextRules()
    var hostMeasure: LoomNativeControlMeasure?
    var pinchPath: [PinchedView] = []
    var swipeIcons: LoomRevealIconFactory?
    var claimedSwipe: ((LoomInputEvent) -> Void)?
    #endif
    private var publishedSize: CGSize?
    var cancelScrollEnd: () -> Void = {}
    var windowScroll: (() -> Void)?
    var liveScrollRests = false
    var glideStarted: (Element) -> Void = { _ in }
    var hostWheel: ((CGPoint, HostWheel) -> Bool)?
    var claimedWheel: ((CGPoint, HostWheel) -> Void)?
    var userScrolled: () -> Void = {}
    var pageSwipes: [ObjectIdentifier: PageSwipe] = [:]
    var slides: [ObjectIdentifier: Slide] = [:]
    var elasticEdge: ElasticEdge?
    var landed = false
    weak var documentLiveScroll: Element?
    var documentLiveScrollOffset: CGFloat = 0
    var cancelLiveEnd: () -> Void = {}
    private var swipePress = false
    private var pendingFieldText: [String: String] = [:]
    #if os(Linux) || os(Windows)
    private var carried: Carried?
    #endif
    private var shown = false
    private var drawing = false
    private weak var frameRoot: Screen?
    private(set) var frameNumber: UInt64 = 0
    private(set) var scale = 1.0
    let themeListeners = LoomThemeListeners()
    struct Described: Hashable { let id: UInt64, part: UInt32 }
    var described: [Described: Access.Node] = [:]
    var busySpeech = BusySpeech()
    private let loadMore = LoomLoadMoreTracker()
    private var unrevealed: Element?
    private(set) weak var focused: Element?
    private var wantedFocus: (id: String, selectAll: Bool)?
    var wantedShakes: [String: Bool] = [:]
    private weak var leaving: Field?
    var nested: [String: Screen] = [:]
    private var nestedBefore: [String: Screen] = [:]
    private(set) var flights: Flights?
    weak var parent: Screen?
    private(set) weak var hostElement: Element?
    private var layoutOriginAtPaint = CGPoint.zero
    private var hoveredChild: Screen?
    private var childPointer = CGPoint.zero
    private weak var pressedChild: Screen?
    private weak var secondaryChild: Screen?
    private weak var draggedChild: Screen?
    private(set) var placement = Affine()
    var keyScreen: (() -> Screen?)?
    var hasKeyboard = { true }
    var paintsBackground = true
    var startsSourcesOnOpen = true
    private let children = ChildScreens()
    private weak var sizedBy: Screen?
    private var isOpen = false
    var raised: [String: RaisedLayer] = [:]
    var lifted: [String: Screen] = [:]
    private var beganNumber: UInt64?
    private var awaitsPictures = false
    var embedded: ((String) -> Screen?)? {
        didSet {
            type.measureChild = embedded == nil ? nil : { [weak self] in self?.measureChild($0, offered: $1) }
            guard isOpen else { return }
            invalidateLayout()
            loom_host_redraw()
        }
    }
    var emitted: ((String, [Value]) -> Bool)?
    var needsFlush: (() -> Void)?
    var served: ((Screen) -> Void)?
    var rowsChanged: (() -> Void)?
    var spoilersChanged: (() -> Void)?
    var onFieldSync: ((Field?, Bool) -> Void)?
    var typed: ((String, String, Int) -> Void)?
    var pressed: ((String, String, Range<Int>) -> Bool)?
    var submitted: ((String, String) -> Void)?
    var returned: (() -> Void)?
    var opened: ((String) -> Void)?
    #if !os(Android)
    private(set) lazy var physicsSimulation = makePhysics()
    private(set) lazy var gamePictures = physicsSimulation.map { GamePictures($0, images) }
    var physicsLetterSets: [ObjectIdentifier: WeakPhysicsLetters] = [:]
    private var syncedBodies: BodySyncStamp?
    private(set) lazy var scenes = SceneDriver3D.applies(to: document) ? Scenes(self) : nil
    #endif
    #if os(Linux) || os(Windows)
    private var secretInputs: [String: DesktopSecretInput] = [:]
    private var refreshingInputs = false
    private(set) lazy var sound = LoomAudioPlugin.applies(to: document) ? LoomAudioPlugin(view: self) : nil
    #endif
    var resized: ((CGSize) -> Void)?
    var arranged: ((CGSize, Double, Double) -> Void)?
    var title: String
    let initialSize: CGSize
    private(set) var fixtureSteps: [Options.Step] = []

    var runtime: LoomRuntime { session.runtime }

    fileprivate struct Compiled {
        let path, source, prelude, host: String
        let libraries: LoomLibraries
        let modules: [(String, String?, LoomModuleSource)]
        let resources: [(String, String?)]
        let files: Set<String>
        let document: Document
    }

    final class Cache {
        fileprivate var last: Compiled?
        var files: Set<String> = []

        init(_ other: Cache? = nil) { (last, files) = (other?.last, other?.files ?? []) }
    }

    static func load(_ options: Options, prelude: Prelude, cache: Cache?) throws -> Document {
        guard let url = options.screen else { throw Failure(Options.usage) }
        let path = LoomScreenBuild.sourceFile(url).path
        do {
            return try compile(url, prelude: prelude, cache: cache)
        } catch let error as CompileError {
            throw Failure("\(error.file ?? path):\(error.line):\(error.column): \(error.message)")
        } catch {
            throw Failure("\(path): \(error.localizedDescription)")
        }
    }

    static func compile(_ url: URL, prelude: Prelude, source text: String? = nil, registry: LoomLibraries? = nil, cache: Cache? = nil) throws -> Document {
        let source = try text ?? String(contentsOf: url, encoding: .utf8)
        let file = LoomScreenBuild.sourceFile(url)
        let folder = file.deletingLastPathComponent()
        let libraries = registry ?? prelude.libraries
        let svg = LoomSVG.fileResolver(base: folder)
        let root = LoomScreenBuild.moduleRoot(from: folder)
        let files = LoomScreenBuild.moduleFiles(root: root)
        if let hit = cache?.last, hit.path.utf8.elementsEqual(file.path.utf8),
           hit.source.utf8.elementsEqual(source.utf8), hit.prelude.utf8.elementsEqual(prelude.text.utf8),
           hit.libraries === libraries, hit.host.utf8.elementsEqual(LoomHostModules.source.utf8),
           hit.modules.allSatisfy({ path, importer, old in
               guard let now = try? files(path, importer) else { return false }
               return old.id.utf8.elementsEqual(now.id.utf8) && old.text.utf8.elementsEqual(now.text.utf8)
           }), hit.resources.allSatisfy({ name, old in
               let now = svg(name)
               if let old, let now { return old.utf8.elementsEqual(now.utf8) }
               return old == nil && now == nil
           }) {
            cache?.files = hit.files
            return hit.document
        }
        var modules: [(String, String?, LoomModuleSource)] = []
        var resources: [(String, String?)] = []
        var read: Set<String> = []
        defer { cache?.files = read }
        let document = try LoomCompiler.compile(source, prelude: prelude.source.prepared.get(), libraries: libraries,
                                                 resources: { name in
            let value = svg(name)
            read.insert(folder.appendingPathComponent(name).path)
            resources.append((name, value))
            return value
        }, modules: { path, importer in
            read.insert(LoomScreenBuild.moduleFile(path, importedBy: importer, root: root).path)
            let value = try files(path, importer)
            modules.append((path, importer, value))
            return value
        }, sourceID: file.path)
        cache?.last = Compiled(path: file.path, source: source, prelude: prelude.text, host: LoomHostModules.source,
                               libraries: libraries, modules: modules, resources: resources, files: read,
                               document: document)
        return document
    }

    init(_ options: Options, state extra: [String: Value] = [:], host: ScreenLibraries? = nil, fixture: Fixture? = nil, cache: Cache? = nil) throws {
        guard let screenURL = options.screen else { throw Failure(Options.usage) }
        self.options = options
        trust = .app
        let cache = cache ?? (options.watch ? Cache() : nil)
        self.cache = cache
        let prelude = try Prelude.cached(options.prelude, refresh: cache != nil)
        self.fixture = fixture
        let scenario = try fixture?.scenario ?? Scenario(options.mock, name: options.scenario)
        self.scenario = options.watch ? scenario : nil
        chosenTheme = { try Self.palette(options, mockTheme: scenario.theme) }
        theme = try Self.palette(options, mockTheme: scenario.theme)
        images = try Images(icons: options.icons, media: options.media)
        environment = try Environment(options.strings)
        for (key, value) in scenario.strings { environment.strings[key] = value.text }
        var document = try fixture?.document ?? Self.load(options, prelude: prelude, cache: cache), registry = fixture?.registry ?? prelude.libraries
        #if os(Linux) || os(Windows)
        if fixture == nil, let folder = options.overrides {
            let served = UserScreens.serve(screenURL.deletingPathExtension().lastPathComponent, bundled: document, from: screenURL, prelude: prelude, in: folder)
            (document, registry) = (served.document, served.libraries)
        }
        #endif
        self.document = document
        clock = Clock()
        tooltips = Tooltips(clock)
        mock = Mock(scenario.libraries, clock: clock)
        type = Typesetter(palette: theme, images: images)
        painter = Painter(type: type, images: images, clock: clock, document: document)
        environment.type = type
        let images = images
        environment.sizes = { images.size($0) }
        environment.symbols = { images.drawsSymbol($0) }
        images.prepare(document.constantImageNames)
        state = scenario.state.merging(extra) { $1 }
        registry = clock.install(in: registry, for: document)
        libraries = fixture == nil ? (host ?? mock).libraries(registry, for: document) : registry
        opensRightToLeft = scenario.rightToLeft
        updates = options.isFixture ? [:] : scenario.update
        shade = options.background ?? document.meta["background"]?.asString
        title = options.title ?? (document.title.isEmpty ? screenURL.deletingPathExtension().lastPathComponent : document.title)
        initialSize = options.size ?? Self.size(scenario, document, isFixture: options.isFixture)
        size = initialSize
        painter.nativeControls = prelude.nativeControls
        painter.isFixture = options.isFixture
        fixtureSteps = options.isFixture ? try scenario.steps() : []
        painter.changingNodes = document.contentTransitionNodes
        painter.swappingNodes = document.containerTransitionNodes
        dress(nil)
    }

    init(document: Document, title: String, size: CGSize, state: [String: Value], rightToLeft: Bool = false, palette: Palette? = nil, images shared: Images? = nil, libraries: LoomLibraries = .standard, trust: LoomTrust = .app, fallback: LoomEnvironment? = nil) throws {
        (options, cache, scenario) = (nil, nil, nil)
        self.trust = trust
        theme = try palette ?? Palette(file: nil, name: "Day")
        let images = try shared ?? Images(icons: nil, media: nil)
        self.images = images
        environment = try Environment(nil)
        environment.sizes = { images.size($0) }
        environment.symbols = { images.drawsSymbol($0) }
        environment.fallback = fallback
        clock = Clock()
        tooltips = Tooltips(clock)
        mock = Mock([:], clock: clock)
        type = Typesetter(palette: theme, images: images)
        painter = Painter(type: type, images: images, clock: clock, document: document)
        environment.type = type
        shade = document.meta["background"]?.asString
        (self.document, self.title, self.state, self.libraries, opensRightToLeft, updates) = (document, title, state, clock.install(in: libraries, for: document), rightToLeft, [:])
        (self.size, initialSize) = (size, size)
        painter.changingNodes = document.contentTransitionNodes
        painter.swappingNodes = document.containerTransitionNodes
        dress(nil)
    }

    private static func size(_ scenario: Scenario, _ document: Document, isFixture: Bool) -> CGSize {
        func side(_ name: String, _ chosen: Double?, _ usual: Double) -> Double {
            chosen ?? (isFixture ? document.meta[name]?.asDouble.flatMap { (1...2048).contains($0) ? $0 : nil } : nil) ?? usual
        }
        return CGSize(width: side("width", scenario.width, isFixture ? 400 : 420), height: side("height", scenario.height, 700))
    }

    func change(_ animation: Double, _ body: (LoomRuntime) -> Void) {
        if animation > 0 { runtime.animateNextFlush(animation) }
        body(runtime)
    }

    func setSecretText(_ text: String?, for name: String) {
        guard !name.isEmpty, type.setSecret(text, for: name) else { return }
        func relayout(_ e: Element) {
            if e.kind == .text, e.style.secretText == name { e.invalidateLayout() }
        }
        relayout(runtime.root)
        runtime.root.forEachDescendant(relayout)
        loom_host_redraw()
    }

    func count(_ slot: String) -> Int { runtime.value(of: slot)?.asList?.count ?? 0 }

    private static func palette(_ options: Options, mockTheme: String?) throws -> Palette {
        if SystemTheme.isDark, let dark = try? Palette(file: options.theme, name: options.resolvedTheme(mockTheme: mockTheme, systemIsDark: true)) { return dark }
        return try Palette(file: options.theme, name: options.resolvedTheme(mockTheme: mockTheme))
    }

    func followSystemTheme() {
        guard let palette = try? chosenTheme?(), palette.isDark != theme.isDark else { return }
        wear(palette)
        loom_host_redraw()
    }

    func takeTheme(of other: Screen) {
        (theme, chosenTheme, wearsOpenerTheme) = (other.theme, other.chosenTheme, true)
        dress(tokenState)
    }

    #if os(Linux) || os(Windows)
    func keepOpenerTheme(of old: Screen) {
        takeTheme(of: old)
        if let edited = try? chosenTheme?() { wear(edited) }
    }

    func shows(_ other: Screen) -> Bool {
        document == other.document && themeIdentity == other.themeIdentity && environment.strings == other.environment.strings && scenario == other.scenario
    }

    func continues(_ old: Screen) {
        let edited = scenario?.edits(since: old.scenario ?? Scenario()) ?? [], carried = Carried(old)
        state.merge(carried.slots.filter { !edited.contains($0.key) }) { $1 }
        state["$focusedField"] = nil
        updates = updates.filter { edited.contains($0.key) }
        self.carried = carried
    }
    #endif

    func repaint(dark: Bool) {
        guard let palette = try? Palette(file: nil, name: dark ? "Night" : "Day") else { return }
        wear(palette)
    }

    func wear(_ palette: Palette) {
        let keepsLayout = !isOpen || palette.hasFonts(of: theme)
        theme = palette
        dress(tokenState)
        if !keepsLayout { runtime.invalidateAllLayout() }
    }

    private func follow(scale: Double) {
        guard scale != self.scale else { return }
        self.scale = scale
        themeListeners.notify()
    }

    private func invalidateLayout() {
        runtime.invalidateAllLayout()
        let parent = sizedBy
        sizedBy = nil
        parent?.invalidateLayout()
    }

    private func prepare(_ child: Screen, for e: Element) {
        if !child.keepsTheme, LoomChildDocumentPolicy.shouldApplyTheme(previous: child.themeIdentity, next: themeIdentity) { child.wear(theme) }
        children.write(e, to: child)
    }

    private func measureChild(_ e: Element, offered: CGSize) -> CGSize? {
        guard !ChildScreens.takesOffer(e, offered), let child = embedded?(Painter.source(e)) else { return nil }
        prepare(child, for: e)
        child.sizedBy = self
        child.follow(scale: scale)
        child.session.engine.scale = CGFloat(scale)
        let result = child.session.size(maxWidth: offered.width)
        child.syncInputs()
        return result
    }

    private func dress(_ state: Value?) {
        tokenState = state
        var palette = theme
        palette.apply(tokens: [document.meta["tokens"], state])
        type.palette = palette
        background = shade == "clear" ? palette.ink(.token("background"), "background") : palette.ink(shade.flatMap { ColorRef(string: $0) }, "background")
        themeListeners.notify()
    }

    private func open() -> LoomLayoutSession {
        #if !os(Android)
        if LoomPhysicsSimulation.applies(to: document) { Loom2D.registerFunctions() }
        #endif
        let images = images, clock = clock
        let state = rightToLeft ? state.merging(["env.rtl": .bool(true)]) { $1 } : state
        var installed = overlayEffects.install(in: scrollActions.install(in: libraries, for: document), for: document)
        #if !os(Android)
        if let scenes { installed = scenes.install(in: installed) }
        #endif
        func makeSession() -> LoomLayoutSession {
            LoomLayoutSession(document: document, state: SystemDisplay.settings.seeded(state, for: document), measurer: type, environment: environment, libraries: fixture?.libraries(installed) ?? installed, trust: trust, maximumElements: maximumElements, visibleRowsOnly: true,
                              imageSizes: { images.size($0) })
        }
        let made = fixture?.diagnostics.map { $0.withRecording(makeSession) } ?? makeSession()
        made.engine.rightToLeft = rightToLeft
        made.engine.holdsHiddenPages = made.runtime.hasPagers && !made.runtime.hasGeometryBindings
        made.runtime.profiler = fixture?.profiler
        made.runtime.actionTimerClock = { [weak self] in self?.timer($0, $1, $2) }
        fixture?.prepare(made.runtime)
        made.runtime.delegate = self
        made.flushed = { [weak self, weak made, transitions = painter.transitions] in
            transitions.flushed($0, animation: $1)
            if let self, let made, self.type.spoilers.cover(outside: made.runtime.root) { self.spoilersChanged?() }
        }
        made.willMoveRows = { [weak self] in self?.pictureMovingRows($0) }
        SystemDisplay.adopt(made.runtime, given: state)
        if document.meta["requires"] == nil, !document.handlers.contains(where: { $0.name == Document.openingMetaHandler }) {
            self.state = [:]
        }
        painter.swipes.perform = { [weak runtime = made.runtime] in runtime?.perform(action: $0, on: $1, arguments: $2) }
        painter.swipes.reducesMotion = { [weak self] in self?.reducesMotion ?? false }
        painter.follow(made)
        openedSession = made
        if startsSourcesOnOpen { made.runtime.activateSources() }
        isOpen = true
        return made
    }

    func loomRuntime(_ runtime: LoomRuntime, emitted name: String, args: [Value]) {
        if let emitted, emitted(name, args) { return }
        Log.note("event \(name)(\(args.map(\.text).joined(separator: ", ")))")
    }

    func loomRuntimeNeedsFlush(_ runtime: LoomRuntime) {
        needsFlush?()
        loom_host_redraw()
    }

    func loomFrames(maxFps: Double, _ tick: @escaping (Double) -> Void) -> () -> Void {
        loom_host_redraw()
        let id = clock.frames.add(maxFps: maxFps, initialTimestamp: drawing ? clock.advanced : nil, tick: tick)
        return { [weak clock] in clock?.frames.remove(id) }
    }

    func loomRuntimeWillScheduleActions(_ runtime: LoomRuntime) { Desktop.followTimers(of: self) }

    func frame(_ size: CGSize, scale: Double, time: Double, on canvas: Canvas = Canvas()) {
        placement = Affine()
        painter.drift = .zero
        frame(size, scale: scale, time: time, on: canvas, rootScreen: self, number: frameNumber &+ 1)
    }

    private func frame(_ size: CGSize, scale: Double, time: Double, on canvas: Canvas, rootScreen: Screen, number: UInt64) {
        let resumingFrames = frameRoot !== rootScreen || number &- frameNumber > 1
        frameRoot = rootScreen
        frameNumber = number
        arranged?(size, scale, time)
        if size != self.size || !shown { resized?(size) }
        if size != self.size {
            painter.hostMenu?.fit(in: size)
            if let menu = painter.menu, menu.frame.maxX > size.width || menu.frame.maxY > size.height { painter.menu = nil }
        }
        var canvas = canvas
        canvas.scale = scale
        self.size = size
        shown = true
        drawing = true
        defer { drawing = false }
        follow(scale: scale)
        painter.embed = embedded.map { find in { [weak self, weak rootScreen] name, element, canvas, rect, radii in
            if let self, let layer = self.raised[name] {
                if layer.presented != nil, let rootScreen { layer.screen.beginAhead(of: rootScreen, at: time) }
                self.paint(layer, in: rect, radii, on: canvas, betweenFrames: false)
                return true
            }
            if let self, let child = self.lifted[name] {
                child.painter.paintLifted(in: rect, radii, on: canvas)
                return true
            }
            guard let self, let rootScreen, let child = find(name) else { return false }
            self.prepare(child, for: element)
            self.nested[name] = child
            child.parent = self
            child.hostElement = element
            child.layoutOriginAtPaint = self.window(element).apply(.zero)
            let shift = Affine.translation(Double(rect.minX), Double(rect.minY))
            self.painter.host(child.painter, isBelow: name == "below", in: rect, shift, on: canvas)
            child.placement = shift.then(canvas.place).then(.translation(-Double(child.painter.drift.x), -Double(child.painter.drift.y)))
            canvas.clipping(rect, radii) { inner in
                var inner = inner
                inner.t = shift.then(canvas.t)
                child.frame(rect.size, scale: scale, time: time, on: inner, rootScreen: rootScreen, number: number)
            }
            return true
        } }
        clock.advance(to: time, resumingFrames: resumingFrames, with: rootScreen.clock)
        type.spoilers.time = time
        type.sweep()
        session.engine.scale = CGFloat(scale)
        painter.dustLimit = runtime.trust == .untrusted ? 300 : nil
        painter.trusted = runtime.trust == .app
        painter.replicaLimit = LoomReplicas.limit(runtime.trust)
        painter.silhouetteLimit = AlphaMorphologyPlan.limit(blur: 64, trust: runtime.trust)
        painter.scale = CGFloat(scale)
        takeUpdates()
        if publishedSize != size {
            publishedSize = size
            runtime.publishViewSize(size)
        }
        keepElements()
        let backend = GlassSetting.active
        if backend != laidOutGlass {
            if laidOutGlass != nil { runtime.invalidateAllLayout() }
            laidOutGlass = backend
        }
        if parent == nil { GlassSetting.report() }
        stepSlides(at: time)
        stepEdge()
        var root = layout(in: size)
        #if os(Linux) || os(Windows)
        if let carried {
            self.carried = nil
            restore(carried)
            root = layout(in: size)
        }
        #endif
        let scrolling = scrollActions.update(self, session: session, time: time)
        if followBar() { root = layout(in: size) }
        if let e = unrevealed {
            unrevealed = nil
            if e === painter.field?.element || e === painter.timeEntry?.element || e === focused {
                reveal(e, pages: false)
                root = layout(in: size)
            }
        }
        if documentLiveScroll != nil {
            if liveScrollRests { endLiveScroll() } else { followLiveScroll() }
            root = runtime.hasPendingChanges ? layout(in: size) : runtime.root
        }
        func settle() {
            for _ in 0..<4 {
                #if !os(Android)
                scenes?.pendingLayout = true
                #endif
                let appeared = session.runAppearanceHandlers(), cleared = clearQueries(), measured = runtime.publishGeometry(feedback: .heldUntilSettled)
                guard appeared || cleared || measured else { break }
                root = layout(in: size)
            }
        }
        settle()
        if let field = leaving {
            leaving = nil
            if painter.field === field {
                focus(nil)
                root = layout(in: size)
            }
        }
        if let wanted = wantedFocus, hasKeyboard() {
            wantedFocus = nil
            if focusField(wanted.id, selectAll: wanted.selectAll) { root = layout(in: size) }
        }
        if !wantedShakes.isEmpty {
            let wanted = wantedShakes
            wantedShakes = [:]
            for (id, silent) in wanted { shake(id, silent: silent) }
            root = layout(in: size)
        }
        if startSlides(at: time) { root = layout(in: size) }
        checkReorder()
        if let e = focused, !LoomFocusTraversal.isVisible(e, in: runtime, forTab: false) { focused = nil }
        if let e = drag, !fieldIsVisible(e) || (e.style.disabled || isBusy(e)) && (e.kind == .colorPicker || e.kind == .stepSlider || SeekBar.hasKnob(e)) {
            (drag, painter.scrub) = (nil, nil)
        }
        followSteps(dragged: drag, at: time)
        if let pressed = painter.pressed, pressed.kind == .button || clearing, pressed.style.disabled || isBusy(pressed) {
            cancelLongPress()
            painter.pressed = nil
            buttonPressCancelled = true
        }
        if let e = painter.presses.target ?? painter.ripples.target, e.style.disabled || isBusy(e) { endPress() }
        if let selection = painter.selection {
            let e = selection.element
            if !fieldIsVisible(e) || e?.style.selectable != true || e.map({ type.selectable($0).text }) != selection.text { painter.selection = nil }
        }
        if let field = painter.field {
            if field.element.map(Field.opens) == false || !fieldIsVisible(field.element) {
                focus(nil)
            } else {
                let changed = field.sync()
                reveal(field, always: changed)
                if changed { onFieldSync?(field, false) }
            }
        }
        if let drag = painter.textDrag, !drag.isCurrent(with: painter.field) { cancelTextDrag() }
        let closed = painter.texts.syncSearches(in: runtime)
        for e in closed { reportFocus(e, focused: false, responder: false) }
        if !closed.isEmpty, runtime.hasPendingChanges { root = layout(in: size) }
        adjusted = nil
        if let entry = painter.timeEntry {
            if let e = entry.element, isShown(e), !e.style.disabled { entry.sync(e) } else { focus(nil) }
        }
        let tokens = document.meta["tokensState"]?.asString.flatMap { runtime.value(of: $0) }
        if tokens != tokenState {
            dress(tokens)
            if !themeListeners.isEmpty { root = layout(in: size) }
        }
        if rootScreen === self { flights?.step(at: time) }
        painter.flights = rootScreen.flights.flatMap { $0.isIdle ? nil : $0 }
        if painter.flights?.update(self) == true {
            root = layout(in: size)
            settle()
        }
        painter.tabs?.sync(self)
        if let pins = painter.rowPins {
            pins.update(self)
            root = runtime.root
        }
        let swiping = painter.swipes.update(root: root)
        if parent == nil {
            GlassHost.size = size
            GlassHost.scale = scale
            GlassClock.frame(time)
        }
        painter.time = time
        painter.mediaOffset = clock.mediaOffset
        painter.reducesMotion = reducesMotion
        painter.tilts.pointer = pointer
        painter.tilts.scale = scale
        painter.focusRing = focused == nil ? nil : { [weak self] in self?.focusRing }
        overlayEffects.start(limit: OverlayEffectPlan.limit(for: runtime.trust), rightToLeft: self.rightToLeft, still: reducesMotion) { [unowned self] in elementFrame($0) }
        painter.overlays = overlayEffects.count == 0 ? nil : { [unowned self] canvas in overlayEffects.draw(at: time) { painter.overlay($0, canvas, $1, $2) } }
        (nestedBefore, nested) = (nested, [:])
        #if !os(Android)
        if let physics = physicsSimulation {
            let stamp = BodySyncStamp(changes: runtime.changeCount, moves: session.engine.moveCount, rows: session.rowGeneration, scale: scale)
            if stamp != syncedBodies {
                syncedBodies = stamp
                physics.sync()
            }
            physics.followScrolls()
            painter.bodies = physics
            painter.confetti = { [unowned self] e, canvas in paintConfetti(in: e, canvas) }
            painter.physicsLetters = { [unowned self] e, placed, canvas, visible in paintPhysicsLetters(e, placed, canvas, visible) }
            if let gamePictures { painter.game = { [unowned self] in gamePictures.paint($0, $1, $2, turn: painter.turn, visible: $3) } }
        }
        #endif
        painter.settleToggles()
        #if !os(Android)
        if let scenes {
            scenes.sync()
            if let panels = scenes.panels {
                panels.bodies = physicsSimulation
                painter.bodies = panels
            }
            painter.scene = { [unowned self] in scenes.paint($0, $1, $2, $3, turn: painter.turn, visible: $4) }
        }
        #endif
        awaitsFrame = false
        let wake = timed(.painter) { painter.paint(root, size: size, background: paintsBackground ? background : .clear, on: canvas) }
        lifted.values.forEach { $0.painter.finishLifted() }
        raised.values.forEach { $0.screen.painter.finishRaised() }
        for child in nested.values {
            child.painter.finishRaised()
            if child.awaitsPictures { child.finishPictures() }
        }
        drawnPointer = pointerLook
        if parent == nil { closeStaleMenu() }
        if parent == nil, painter.hostMenu == nil, let tip = tooltip { painter.paint(tooltip: tip.text, at: tip.at, in: size, on: canvas) }
        let hinting = PointerLock.paintHint(on: self, canvas, at: time)
        if let child = pressedChild, !nested.values.contains(where: { $0 === child }) {
            if hosts(child) {
                child.cancelReorder()
                child.releaseBar()
            } else {
                settlePress(endsScrub: false)
            }
        }
        for child in nestedBefore.values where !nested.values.contains(where: { $0 === child }) {
            child.cancelScroll()
            child.releaseKeys()
        }
        nestedBefore = [:]
        let rowsChanged = hoveredRows != session.rowGeneration || landed
        hoveredRows = session.rowGeneration
        landed = false
        if let child = hoveredChild, !nested.values.contains(where: { $0 === child }) {
            exitChild(at: nil)
            hoverAfterScroll(childPointer)
        } else if let pointer {
            if rowsChanged || hoverHandler.element.map(hoverUnavailable) == true { hoverAfterScroll(pointer) }
        }
        if nested.values.contains(where: { $0.painter.rowPins?.moved == true }), let p = hoveredChild == nil ? pointer : childPointer { hoverAfterScroll(p) }
        if let child = pinchedChild, !nested.values.contains(where: { $0 === child }) { cancelPinch() }
        if hoveredChild == nil, let pointer {
            let drawsAgainSoon = swiping || scrolling || !slides.isEmpty || [wake, painter.paced].contains { $0.map { $0 <= 1.0 / 30 } == true }
            if cursorChecks.isDue(at: pointer, time: time, drawsAgainSoon: drawsAgainSoon) {
                let kind = cursor(at: pointer)
                shownCursor = kind
                loom_cursor(kind)
            }
        }
        publish()
        var speaking: Double?
        if parent == nil {
            loom_host_shield(showsGuarded)
            speaking = describe(at: time)
        }
        #if os(Linux) || os(Windows)
        sound?.didRender()
        tiltsMoved()
        #endif
        if painter.flights == nil || rootScreen === self { finishPictures() }
        for screen in painter.flights != nil && rootScreen === self ? documents : [self] { screen.sendTimerEvents() }
        sendMediaEvents()
        for layer in raised.values where layer.presented != nil {
            layer.screen.sendTimerEvents()
            layer.screen.sendMediaEvents()
        }
        for then in overlayEffects.takeFinished() { then() }
        loadMore.check(runtime) { _ = runtime.handle("loadMore", [.string($0)]) }
        if parent == nil, pinsLag { painter.again(0) }
        #if os(Linux) || os(Windows)
        if hostingView?.slotsLag == true { loom_host_redraw() }
        #endif
        drawnDue = clock.next
        let due = [drawnDue, rootScreen === self ? flights?.next : nil].compactMap { $0 }.min().map { max(0, $0 - time) }
        if let next = [painter.wake, due, hinting, speaking, swiping || scrolling || !slides.isEmpty || elasticEdge?.isHeld == false ? 1.0 / 60 : nil].compactMap({ $0 }).min() { loom_host_wake(next) }
        if let paced = painter.paced { loom_host_pace(paced) }
    }

    var pinsLag: Bool { painter.rowPins?.lags == true || nested.values.contains(where: \.pinsLag) }

    var shownDocuments: [String: Screen] { nested.merging(nestedBefore) { now, _ in now } }
    var hosting: (parent: Screen, element: Element)? { parent.flatMap { parent in hostElement.map { (parent, $0) } } }

    var isInWindow: Bool {
        shown && (Desktop.screen === self || parent.map { parent in parent.isInWindow && parent.shownDocuments.values.contains { $0 === self } } == true)
    }

    func isDrawn(with window: Screen) -> Bool { frameRoot === window && frameNumber == window.frameNumber }

    private func beginAhead(of window: Screen, at time: Double) {
        guard !isDrawn(with: window), beganNumber != window.frameNumber else { return }
        beganNumber = window.frameNumber
        stepSlides(at: time)
        _ = startSlides(at: time)
        if !slides.isEmpty { painter.asksFrame(1.0 / 60) }
        painter.beginAhead(in: hostingView?.bounds.size ?? size, at: time)
    }

    func openFlights() -> Flights {
        if let flights { return flights }
        let opened = Flights()
        take(opened)
        return opened
    }

    func take(_ flights: Flights) {
        self.flights = flights
        painter.flightsPaint = { [unowned self] canvas in
            guard frameRoot === self else { return }
            flights.paint(on: canvas, in: self)
            for screen in documents where screen.painter.flights != nil {
                screen.painter.animations.end()
                if screen !== self { screen.finishPictures() }
            }
        }
    }

    private func sendTimerEvents() {
        for (e, action, event) in painter.takeFireTimerEvents() {
            runtime.perform(action: action, on: e, arguments: [.string(event.rawValue)])
        }
    }

    private func sendMediaEvents() {
        for (e, event) in painter.mediaPlayers.takeEvents() { if let action = e.style.onChange { runtime.perform(action: action, on: e, arguments: [event]) } }
    }

    private func finishPictures() {
        awaitsPictures = painter.awaitsParts
        guard !awaitsPictures else { return }
        #if !os(Android)
        let wasDrawing = drawing
        drawing = true
        defer { drawing = wasDrawing }
        scenes?.finish(turn: painter.turn)
        gamePictures?.finish(turn: painter.turn)
        #endif
    }

    var isShielded = false
    var isHeldFromCapture: () -> Bool = { false }
    var showsGuarded: Bool { isShielded || painter.showsGuarded || nested.values.contains(where: \.showsGuarded) || painter.departures.contains(where: \.window.showsGuarded) }

    private func takeUpdates() {
        for (name, value) in updates { runtime.set(name, value) }
        updates = [:]
    }

    func measure(width: CGFloat, limit: CGFloat, inset: CGFloat, scale: Double, time: Double) -> (height: CGFloat, list: Element?) {
        if !shown { clock.advance(to: time, resumingFrames: true) }
        session.engine.holdsHiddenPages = false
        let (root, list) = fitList(in: CGSize(width: width, height: limit), inset: inset, scale: scale, time: time)
        return (session.engine.size(root, CGSize(width: width, height: .infinity)).height, list)
    }

    func fitList(in room: CGSize, inset: CGFloat, scale: Double, time: Double) -> (root: Element, list: Element?) {
        if !shown { clock.advance(to: time, resumingFrames: true) }
        takeUpdates()
        keepElements()
        session.engine.scale = CGFloat(scale)
        let viewport = CGSize(width: room.width, height: shown ? size.height : room.height)
        var root = layout(in: viewport)
        let list = topList(root)
        if let list, !list.hasStyleContentInsets, list.contentInsetTop != inset {
            list.contentInsetTop = inset
            list.invalidateLayout()
            root = layout(in: viewport)
        }
        return (root, list)
    }

    func openMenus(under button: CGRect, _ handler: () -> Void) {
        let corner = CGPoint(x: rightToLeft ? button.minX : button.maxX, y: button.maxY)
        (menuPoint, menuButton) = (placement.inverse?.apply(corner) ?? corner, button)
        defer { menuButton = nil }
        handler()
    }

    private func topList(_ e: Element) -> Element? {
        if e.style.hidden { return nil }
        if e.kind == .scroll { return window(e).apply(.zero).y < 1 ? e : nil }
        return e.children.lazy.filter(e.hostsChosenAlternative).compactMap(topList).first
    }

    private func keepElements() {
        gesture?.follow(in: runtime)
        pressing?.follow(in: runtime)
        session.keptElements = keptElements
    }

    private func hosts(_ child: Screen) -> Bool {
        guard let host = child.hostElement, fieldIsVisible(host) else { return false }
        return embedded?(Painter.source(host)) === child
    }

    private var keptElements: [Element] {
        [hostRow, pressedChild?.hostElement, segmenting, painter.field?.element, focused, painter.selection?.element, painter.timeEntry?.element, pinched, painter.pressed, pressing?.element, drag, gesture?.element, painter.reorder?.row, painter.bar.held, hoverHandler.element, scrubbed?.element, scrubHover?.element].compactMap { $0 } + dropTargets + painter.swipes.elements + painter.stepThumbs.values.map(\.element) + scrollActions.keptTargets
    }

    func isBusy(_ e: Element) -> Bool { runtime.hasBusy && e.isInBusySubtree || hosting.map { $0.parent.isBusy($0.element) } == true }

    func hit(_ p: CGPoint, _ match: (Element) -> Bool) -> (element: Element, local: CGPoint)? {
        guard let found = hit(runtime.root, p, { e, _ in match(e) }), !isBusy(found.element) else { return nil }
        return found
    }

    private func pressTarget(_ p: CGPoint, _ match: (Element) -> Bool) -> (element: Element, local: CGPoint)? {
        guard let found = hit(runtime.root, p, { match($0) && ($0.kind != .codeField || Self.codeCell(of: $0, at: $1) != nil) }), !isBusy(found.element) else { return nil }
        return found
    }

    #if os(Linux) || os(Windows)
    private var hostRow: Element? { hostingView?.accessibilityRow }
    private var hostLeavesOut: (Element) -> Bool { hostingView?.leavesOutAccessibilityRow() ?? { _ in false } }
    private func hostShows(_ e: Element) -> Bool { hostingView?.prepareAccessibilityRowAction(e) != false }
    private func hostKeepsFocus(at p: CGPoint) -> Bool { hostingView?.preservesPointerFocus?(p) == true }
    private func checksWindowPointer(_ e: Element) -> Bool { hostingView?.checksWindowPointer(e) == true }
    private func pressedHit(_ e: Element, at p: CGPoint) -> CGPoint? { hostingView.map { $0.pressedHit(e, at: p) } ?? hit(p, { $0 === e })?.local }
    private func windowPointerHit(_ e: Element, at p: CGPoint) -> CGPoint? {
        hostingView.flatMap { $0.windowPointerHit(e, in: $0.window, at: $0.convert(p, to: nil))?.local }
    }
    #else
    private var hostRow: Element? { nil }
    private var hostLeavesOut: (Element) -> Bool { { _ in false } }
    private func hostShows(_ e: Element) -> Bool { true }
    private func hostKeepsFocus(at p: CGPoint) -> Bool { false }
    private func checksWindowPointer(_ e: Element) -> Bool { false }
    private func pressedHit(_ e: Element, at p: CGPoint) -> CGPoint? { hit(p, { $0 === e })?.local }
    private func windowPointerHit(_ e: Element, at p: CGPoint) -> CGPoint? { nil }
    #endif

    func barHits(at p: CGPoint) -> ScrollBar.Hits {
        var hits = ScrollBar.Hits()
        _ = hit(runtime.root, p) { hits.found($0, $1) }
        return hits
    }

    private func hitChildren(_ e: Element, _ p: CGPoint, _ match: (Element, CGPoint) -> Bool) -> (element: Element, local: CGPoint)? {
        if painter.showsPlainly(e) {
            for child in e.children.reversed() {
                let look = painter.look(child)
                if !look.skipped, let found = hit(child, look, p, match) { return found }
            }
            return nil
        }
        for pin in painter.pins(in: e).reversed() {
            let under = pin.content(p)
            if let found = hit(pin.row, under, match) { return found }
            if hit(pin.row, under, { painter.paints($0, at: $1, in: pin.row) }) != nil { return nil }
        }
        for (child, look) in painter.shownChildren(e, backwards: true) {
            if let found = hit(child, look, p, match) { return found }
        }
        return nil
    }

    private func hit(_ e: Element, _ p: CGPoint, _ match: (Element, CGPoint) -> Bool) -> (element: Element, local: CGPoint)? {
        let look = painter.look(e)
        return look.hidden ? nil : hit(e, look, p, match)
    }

    private func hit(_ e: Element, _ look: Look, _ p: CGPoint, _ match: (Element, CGPoint) -> Bool) -> (element: Element, local: CGPoint)? {
        let leaf = !e.hasChildren
        if look.holdsBody, painter.bodies?.hides(e) == true { return nil }
        if e.kind.isTransparent { return leaf || !painter.childrenReach(p, in: e, look) ? nil : hitChildren(e, p, match) }
        if look.oneSided, Turn(e).facesAway { return nil }
        let frame = e.frame, side = painter.cubes.rest(e), local: CGPoint
        if let side, !side.shows(side.pose(e.layerFrame)) { return nil }
        if side != nil || painter.swipes.swipe(e) != nil || painter.rowPins?.shift(of: e) != nil || look.moves(e) {
            guard let back = painter.pose(e).inverse else { return nil }
            local = back.apply(p)
        } else {
            local = CGPoint(x: p.x.native - frame.origin.x.native, y: p.y.native - frame.origin.y.native)
        }
        let x = local.x.native, y = local.y.native
        let inside = x >= 0 && y >= 0 && x < frame.size.width.native && y < frame.size.height.native
        if !inside && (leaf || look.bounded) { return nil }
        if !leaf, e.kind != .scene3D {
            let content = e.kind.isScroll ? CGPoint(x: x + e.scrollOffset.x.native, y: y + e.scrollOffset.y.native) : local
            let within = painter.bodies?.camera(of: e)?.inverse?.apply(content) ?? content
            if painter.childrenReach(within, in: e, look), let found = hitChildren(e, within, match) { return found }
        }
        guard inside else { return nil }
        #if !os(Android)
        if !leaf, e.kind == .scene3D, let panels = scenes?.panels {
            for panel in panels.hits(in: e, at: local) {
                if let found = hit(panel, local, match) { return found }
                if hit(panel, local, { painter.paints($0, at: $1, in: panel) }) != nil { break }
            }
        }
        #endif
        if e.style.roundHit {
            let radius = min(e.frame.width, e.frame.height) / 2
            guard hypot(local.x - e.frame.width / 2, local.y - e.frame.height / 2) <= radius else { return nil }
        }
        return match(e, local) ? (e, local) : nil
    }

    static func interactive(_ e: Element) -> Bool {
        if Field.takes(e) { return Field.opens(e) }
        return e.kind == .colorPicker || e.kind == .timePicker || e.isInteractive
    }

    static func opensMenu(_ e: Element) -> Bool { e.style.onMenu != nil && !e.style.disabled }

    private static func keepsDoubleClick(_ e: Element) -> Bool {
        Field.takes(e) || [.segments, .stepSlider, .chart, .chartPreview, .chartLegend].contains(e.kind)
    }

    static let repeatedText: UInt32 = 9

    static func modifiers(_ mask: UInt32) -> Value {
        let names: [(bit: UInt32, name: String)] = [(1, "shift"), (8, "cmd"), (4, "option"), (2, "ctrl")]
        return .list(names.filter { mask & $0.bit != 0 }.map { .string($0.name) })
    }

    static func flags(_ mask: UInt32) -> LoomModifierFlags {
        var flags: LoomModifierFlags = []
        if mask & 1 != 0 { flags.insert(.shift) }
        if mask & 4 != 0 { flags.insert(.option) }
        if mask & 16 != 0 { flags.insert(.command) }
        if mask & 2 != 0, mask & 24 != 16 { flags.insert(.control) }
        return flags
    }

    static func mask(_ flags: LoomModifierFlags) -> UInt32 {
        #if os(macOS)
        let command: UInt32 = 24
        #else
        let command: UInt32 = flags.contains(.control) ? 24 : 18
        #endif
        return ([(.shift, 1), (.control, 2), (.option, 4), (.command, command)] as [(LoomModifierFlags, UInt32)]).reduce(0) { flags.contains($1.0) ? $0 | $1.1 : $0 }
    }

    private static func draggable(_ e: Element) -> Bool { e.style.onDrag != nil && !e.style.disabled }

    private static func enabledText(_ e: Element) -> Bool { e.kind == .text && !e.style.disabled }

    #if os(Android)
    private static let textKeepsPress = false
    #else
    private static let textKeepsPress = true
    #endif

    private static func takesPressFirst(_ e: Element) -> Bool {
        [.colorPicker, .timePicker, .codeField, .keyEntry, .tokenField, .searchField].contains(e.kind)
    }

    private static func outranksText(_ e: Element) -> Bool { takesPressFirst(e) || e.kind == .textField && !e.style.disabled }

    private static func scrollable(_ e: Element) -> Bool {
        if e.kind == .scroll { return e.maxScrollOffset > 0 }
        return e.kind == .hscroll && !(e.isPager && e.style.disabled) && e.contentSize.width > e.frame.width
    }

    private func takesText(_ e: Element) -> Bool {
        Self.enabledText(e) || !e.style.id.isEmpty && e.style.id == document.meta["textInteractionOccluder"]?.asString
    }

    private func link(_ e: Element, at local: CGPoint) -> String? {
        guard e.kind == .text else { return nil }
        return type.marks(e, at: local, slop: 1).lazy.filter { $0.shown > 0 }.compactMap(\.link).first
    }

    func link(at p: CGPoint) -> (Element, String)? {
        guard let (e, local) = hit(p, takesText), let target = link(e, at: local) else { return nil }
        return (e, target)
    }

    private func spoiler(at p: CGPoint) -> Element? {
        guard let (e, local) = hit(p, { takesText($0) || Self.interactive($0) }), e.kind == .text,
              type.marks(e, at: local).contains(where: { $0.spoiler && $0.shown == 0 }) else { return nil }
        return e
    }

    private func uncover(_ e: Element) {
        type.spoilers.reveal(e)
        spoilersChanged?()
        if let hosted = type.hosted(e) { return hosted.reveal?() ?? () }
        var p: Element? = e
        while let x = p {
            if let action = x.style.onTextAction {
                return runtime.perform(action: action, on: x, arguments: [.string("reveal"), .string("spoiler"), .null, .double(0), .double(0),
                                                                          .double(Double(e.frame.width)), .double(Double(e.frame.height))])
            }
            p = x.parent
        }
    }

    private func open(_ e: Element, _ link: String) {
        var p: Element? = e
        while let x = p {
            if let action = x.style.onLink { return runtime.perform(action: action, on: x, arguments: [.string(link)], directInput: true) }
            p = x.parent
        }
        if runtime.handle("link", [.string(link)]) { return }
        if let opened { opened(link) } else { loom_host_open_url(link) }
    }

    private func cursor(at p: CGPoint) -> UInt32 {
        if painter.menu != nil || painter.bar.shown != nil || top.painter.hostMenu != nil { return 0 }
        if let drag = painter.textDrag, drag.isActive { return drag.cursor }
        var firstText: (Element, CGPoint)?
        var firstTextOrInteractive: (Element, CGPoint)?
        var name = ""
        let field = hit(runtime.root, p) { e, local in
            if Field.takes(e), Field.opens(e), e.kind != .codeField { return true }
            if firstText == nil, takesText(e) { firstText = (e, local) }
            if firstTextOrInteractive == nil, takesText(e) || Self.interactive(e) { firstTextOrInteractive = (e, local) }
            if name.isEmpty { name = e.style.cursor }
            if name.isEmpty, e.kind == .chartPreview, !e.style.disabled { name = ChartState.of(e).cursor(at: local, in: e.frame.size) }
            return false
        }
        if let (e, local) = field, clears(e, at: local) || token(e, at: local) != nil { return 0 }
        if field != nil { return 2 }
        if let (e, local) = firstTextOrInteractive, !isBusy(e), e.kind == .text,
           type.marks(e, at: local).contains(where: { $0.spoiler && $0.shown == 0 }) { return 1 }
        if let cursor = textActionHit(at: p)?.action.cursor { return CursorName.kind(cursor) }
        if let pointerCursor { return CursorName.kind(pointerCursor(p) ?? "") }
        if let (e, local) = firstText, link(e, at: local) != nil { return 1 }
        if let (e, local) = firstText, name.isEmpty, e.style.selectable, type.selectable(e).covers(local) { return 2 }
        return CursorName.kind(name)
    }

    private func hoverUnavailable(_ target: Element) -> Bool {
        if target.style.disabled { return true }
        var element = target
        while !element.style.hidden {
            if element === runtime.root { return false }
            guard let parent = element.parent else { break }
            element = parent
        }
        return true
    }

    private var pointerLook: PointerLook { PointerLook(painter, at: pointer, tooltip: tooltips.current(in: runtime.root)?.at) }

    private var pointerChangesPicture: Bool {
        guard pointerLook == drawnPointer, (clock.next ?? .infinity) >= (drawnDue ?? .infinity), let pointer else { return true }
        return cursor(at: pointer) != shownCursor
    }

    private func hover(_ point: CGPoint?, leavingAt: CGPoint? = nil, cause: LoomHoverHandler.Cause = .content, redraws: Bool = true) {
        if point == nil { shownCursor = nil }
        var acted = redraws
        pointer = point
        var barHits = ScrollBar.Hits()
        let seeksBar = painter.bar.canShow
        var tooltipHit: (element: Element, local: CGPoint)?
        var topHit: (element: Element, local: CGPoint)?
        var hoverHit: (element: Element, local: CGPoint)?
        let showsTooltip = painter.pressed == nil && gesture?.active != true && painter.reorder?.drag.isActive != true && painter.textDrag?.isActive != true
        if let point, !painter.bar.isPressed {
            _ = hit(runtime.root, point) { e, local in
                let hasBar = !seeksBar || barHits.found(e, local)
                if showsTooltip, tooltipHit == nil, !e.style.tooltip.isEmpty { tooltipHit = (e, local) }
                if topHit == nil, !e.kind.isTransparent { topHit = (e, local) }
                if runtime.hoverHandlers, hoverHit == nil, e.style.onHover != nil && !e.style.disabled { hoverHit = (e, local) }
                return hasBar && topHit != nil && (!showsTooltip || tooltipHit != nil) && (!runtime.hoverHandlers || hoverHit != nil)
            }
        }
        let p = showBar(barHits) ? nil : point
        hoverTextAction(at: p)
        if p == nil { (tooltipHit, topHit, hoverHit) = (nil, nil, nil) }
        let top = topHit.flatMap { !isBusy($0.element) ? $0 : nil }
        if hoverSegments(p, top: top?.element) { acted = true }
        if hoverScrub(p) { acted = true }
        tooltips.aim(at: tooltipHit.flatMap { !isBusy($0.element) ? $0.element : nil } ?? (showsTooltip ? p.flatMap(hostTooltip) : nil), p)
        painter.hovered = top?.element
        #if !os(Android)
        if scenes?.hover(p) == true { acted = true }
        #endif
        if let top, [.chart, .pieChart].contains(top.element.kind) { painter.chartPointer = top.local }
        let found = hoverHit.flatMap { !isBusy($0.element) ? $0 : nil }
        hoverLooks(at: p)
        hoverHandler.update(found, cause: cause, leavingAt: { old in
            guard let point = p ?? leavingAt, LoomLazyAnchor.isAttached(old, in: runtime) else { return nil }
            return window(old).inverse?.apply(point)
        }, perform: {
            acted = true
            runtime.perform(action: $0, on: $1, arguments: $2)
        }, searchAgain: { if point != nil { hover(point) } })
        if !awaitsFrame { awaitsFrame = acted || pointerChangesPicture }
        if awaitsFrame { loom_host_redraw() }
    }

    func child(_ p: CGPoint, stoppingAt blocks: (Element) -> Bool = { Screen.interactive($0) || Screen.draggable($0) }, under passed: [Screen] = []) -> Screen? {
        guard !nested.isEmpty, !files.isEmpty || painter.bar.target(at: p, in: self) == nil else { return nil }
        return hit(p) { blocks($0) || self.screen(in: $0, takes: p, under: passed) }.flatMap { nested[Painter.source($0.element)] ?? raised[Painter.source($0.element)]?.screen ?? lifted[Painter.source($0.element)] }
    }

    private func takesAboveNatives(_ p: CGPoint) -> Bool {
        hit(p) { e in (Self.interactive(e) || Self.draggable(e)) && sequence(first: e, next: \.parent).contains { $0.style.aboveNatives } } != nil
    }

    private func takesOverSunk(_ p: CGPoint) -> Bool {
        hit(p) { e in (Self.interactive(e) || Self.draggable(e)) && !sequence(first: e, next: \.parent).contains { $0.style.belowNatives } } != nil
    }

    private func screen(in e: Element, takes p: CGPoint, under passed: [Screen] = []) -> Bool {
        if e.kind == .media, let layer = raised[Painter.source(e)] {
            guard !passed.contains(where: { $0 === layer.screen }) else { return false }
            return layer.presented.map { $0.isForeground && $0.takes(p) } ?? layer.screen.takesAboveNatives(layer.screen.local(p))
        }
        if e.kind == .media, let child = lifted[Painter.source(e)] { return !passed.contains { $0 === child } && child.takesOverSunk(child.local(p)) }
        guard e.kind == .media, let child = nested[Painter.source(e)], !passed.contains(where: { $0 === child }) else { return false }
        return !child.passesThroughNonInteractive || child.painter.menu != nil || child.hit(child.local(p), Self.interactive) != nil || child.child(child.local(p)) != nil
    }

    func local(_ p: CGPoint) -> CGPoint {
        var point = p
        if let parent, let hostElement {
            let origin = parent.window(hostElement).apply(.zero)
            point.x += layoutOriginAtPaint.x - origin.x
            point.y += layoutOriginAtPaint.y - origin.y
        }
        return placement.inverse?.apply(parent?.placement.apply(point) ?? point) ?? p
    }

    private func preparePress(at p: CGPoint, button: UInt32) -> Bool {
        let target = child(p)
        if button == 0 { pressedChild = target } else { secondaryChild = target }
        if button == 0, painter.bar.target(at: p, in: self) != nil || hostKeepsFocus(at: p) { return true }
        let childKeepsFocus = target.map { child in
            child.painter.menu == nil && child.preparePress(at: child.local(p), button: button)
        } ?? false
        guard button == 0, runtime.declinesFocus, let (e, _) = hit(p, { e in
            e.style.declinesFocus || e.isPointerControl(isInteractive: Self.interactive)
                || self.screen(in: e, takes: p)
        }) else { return childKeepsFocus }
        return e.style.declinesFocus || (e.kind == .media && childKeepsFocus && nested[Painter.source(e)] === target)
    }

    private func blur(keepingFocus: Bool = false) {
        painter.selection = nil
        painter.menu = nil
        if !keepingFocus { focus(nil) }
        for child in nested.values { child.blur(keepingFocus: keepingFocus) }
    }

    private func closeSwipes(except child: Screen? = nil) -> Bool {
        nested.values.filter { $0 !== child }.reduce(painter.swipes.close()) { $1.closeSwipes() || $0 }
    }

    private func pressSwipe(_ p: CGPoint) -> Bool {
        guard let e = painter.swipes.open?.element, let local = swipePoint(e, p) else { return painter.swipes.press(p, inside: false) }
        let row = CGRect(origin: .zero, size: e.frame.size)
        return painter.swipes.press(local, inside: row.contains(local) || row.offsetBy(dx: painter.swipes.offset(e), dy: 0).contains(local))
    }

    func strip(at p: CGPoint) -> Element? {
        hit(p) { $0.kind == .hscroll && !$0.isPager && $0.contentSize.width > $0.frame.width + 1 || painter.scrollsTitles($0) }?.element
    }

    private func swipePoint(_ e: Element, _ p: CGPoint) -> CGPoint? {
        window(e).inverse?.apply(p).applying(.init(translationX: painter.swipes.offset(e), y: 0))
    }

    static var reportsLift = true

    private func swipe(_ p: CGPoint, dx: Double, dy: Double, precise: Bool) -> Bool {
        let swipes = painter.swipes, now = clock.now
        if precise, swipes.tracks || scrollRouter.isClaimed(at: now) {
            scrollRouter.claim(at: now)
            swipes.move(by: CGFloat(dx))
            if swipes.tracksReveal { claimedWheel?(p, HostWheel(dx: dx, dy: dy, precise: precise)) }
            return true
        }
        if dy != 0, abs(dy) >= abs(dx) { swipes.close() }
        guard precise, Self.reportsLift, abs(dx) > abs(dy), painter.reorder?.drag.isActive != true, !scrollRouter.isLocked(at: now) else { return false }
        let held = swipes.open?.element.flatMap { e in swipePoint(e, p).map { CGRect(origin: .zero, size: e.frame.size).contains($0) && RowSwipes.claims(e, at: $0.x) } == true ? e : nil }
        let strip = strip(at: p)
        let row = !swipes.mayBeginRow(dx: dx, dy: dy) ? nil : held ?? hit(runtime.root, p) { e, local in
            RowSwipes.claims(e, at: local.x) && (strip == nil || SwipeOption.fields(e).map(SwipeOption.drags) == false)
        }?.element
        if let row, !isBusy(row), swipes.begin(row, by: CGFloat(dx)) {
            tooltips.dismiss()
        } else if let view = hit(p, { $0.style.onSwipe != nil })?.element {
            swipes.beginView(view, by: CGFloat(dx))
        } else {
            let edged = swipes.open?.element.flatMap { e in SwipeOption.fields(e)?["edge"] == nil ? nil : e }
            guard strip == nil, let owner = row ?? edged, sequence(first: owner, next: \.parent).contains(where: \.isPager) else { return false }
        }
        cancelGlass()
        scrollRouter.claim(at: now)
        if swipes.tracksReveal { claimedWheel?(p, HostWheel(dx: dx, dy: dy, precise: precise)) }
        return true
    }

    func scrollAction(at p: CGPoint, dx: Double, dy: Double, precise: Bool) {
        guard runtime.scrollHandlers else { return }
        _ = scrollView(hit(p) { $0.style.onScroll != nil && !$0.style.disabled }?.element, at: p, dx: dx, dy: dy, precise: precise)
    }

    func lift() -> Bool {
        endScrollGesture(.ended)
        painter.swipes.endWheel()
        let edged = releaseEdge()
        guard painter.swipes.tracks else { return liftScroll() || edged }
        titleWheel = TitleWheel()
        painter.swipes.lift()
        scrollRouter.reset()
        return true
    }

    func move(_ p: CGPoint, held: Bool, modifiers: UInt32 = 0) {
        let rests = !held && restsUnderPointer
        #if !os(Android)
        scenes?.panels?.aim(at: p)
        #endif
        if scrollPoint != p {
            endWindowScroll(.ended)
            if scrollRoute.isResolved { endScrollRoute(.ended) }
        }
        releaseEdge(movedTo: p)
        if !held {
            cancelReorder()
            cancelTextDrag()
            releaseBar()
        }
        if let menu = painter.hostMenu {
            menu.move(p)
            loom_cursor(0)
            return loom_host_redraw()
        }
        painter.bar.isFrozen = held
        if painter.bar.isPressed {
            painter.bar.pointer = p
            _ = followBar()
            return
        }
        if let menu = painter.menu {
            pointer = p
            painter.menu?.selected = menu.command(at: p)
            return loom_host_redraw()
        }
        if let child = held ? pressedChild : child(p) {
            enterChild(child, at: p)
            return child.move(child.local(p), held: held, modifiers: modifiers)
        }
        exitChild(at: p)
        if held, swipePress {
            if let e = painter.swipes.open?.element, let local = swipePoint(e, p) { painter.swipes.aim(local) }
            return
        }
        #if !os(Android)
        if held { scenes?.drag(to: p) } else { scenes?.cancelPress() }
        #endif
        if held { pressedPoint = p }
        if held, let drag = painter.textDrag, drag.isActive || lift(drag, at: p) {
            aim(drag, at: p, modifiers: modifiers)
            hover(p, cause: .move)
            return loom_host_redraw()
        }
        if held, painter.tabs?.drag(self, to: p) == true { return loom_host_redraw() }
        if dragBody(to: p, held: held) { return loom_host_redraw() }
        if held { legendPress?.move(to: p) }
        if !held { cancelGlass() }
        if held, dragGlass(p) { return loom_host_redraw() }
        if held, let e = painter.pressed, e.kind == .segments, let local = local(p, in: e) { painter.dragTitles(e, to: local) }
        if held, let e = drag {
            if e.kind == .chartPreview { slideChart(e, p) } else if e.kind == .slider, e.style.vertical { dragKnob(e, to: p) } else { slide(e, p) }
        }
        if held, selecting, let field = painter.field, let e = field.element {
            if KeyEntry.holds(e) {
                if let local = window(e).inverse?.apply(p) { point("drag", e, at: local, modifiers: modifiers, wasFocused: true) }
            } else {
                select(in: field, e, to: p)
            }
        }
        if held, selectingText, var selection = painter.selection, let e = selection.element, let local = window(e).inverse?.apply(p),
           hypot(p.x - pressStart.x, p.y - pressStart.y) > 2 {
            selection.extend(to: type.selectable(e).offset(local, under: selection.unit != .character))
            painter.selection = selection
            if !selection.range.isEmpty {
                painter.pressed = nil
                pressedLink = nil
                release(at: p)
            }
        }
        if held {
            travel?.move(to: p, threshold: gesture?.element?.style.dragThreshold ?? dragThreshold)
            pull(to: p, modifiers: modifiers)
            dragRow(to: p)
        }
        if let e = painter.presses.target ?? painter.ripples.target {
            let inside = held && pressedHit(e, at: p) != nil
            if held { painter.presses.track(inside: inside, at: clock.now) } else { painter.presses.end(at: clock.now) }
            if !inside { painter.ripples.end(at: clock.now) }
        }
        if !held {
            painter.pressed = nil
            travel = nil
        } else if let e = painter.pressed {
            painter.leftPress = pressedHit(e, at: p) == nil ? e : nil
        }
        hover(p, cause: .move, redraws: !rests)
    }

    private var restsUnderPointer: Bool {
        painter.pressed == nil && painter.presses.target == nil && painter.ripples.target == nil && painter.reorder == nil && !painter.bar.isPressed
            && windowScroll == nil && !scrollRoute.isResolved
    }

    var highlighted: Element? { painter.hoverColored }

    private func hoverLooks(at p: CGPoint?) {
        var colored: Element?, content: Element?
        if let p, painter.hoverColors || painter.stateContent {
            _ = hit(runtime.root, p) { e, _ in
                guard !e.style.disabled else { return false }
                if colored == nil, painter.hoverColors, e.style.hoverColor != nil { colored = e }
                if content == nil, painter.stateContent, painter.changesContent(e) { content = e }
                return (colored != nil || !painter.hoverColors) && (content != nil || !painter.stateContent)
            }
        }
        painter.hoverColored = colored.flatMap { isBusy($0) ? nil : $0 }
        painter.hoverContent = content.flatMap { isBusy($0) ? nil : $0 }
    }

    var reorder: Reorder? { painter.reorder }

    private func pressRow(at p: CGPoint) {
        guard let (loop, row) = hit(p, { _ in true })?.element.reorderableRow else { return }
        if let control = hit(p, Self.interactive)?.element, Field.takes(control) || [.toggle, .slider, .stepSlider, .segments, .colorPicker].contains(control.kind) { return }
        guard let reorder = Reorder(loop, row, session: session, bodies: painter.bodies, at: p) else { return }
        painter.reorder = reorder
        guard reorder.drag.hold else { return }
        reorder.cancelHold = clock.schedule(Reorder.holdDelay) { [weak self, weak reorder] in
            guard let self, let reorder, self.painter.reorder === reorder, !reorder.drag.isActive else { return }
            if reorder.drag.finishHold() { self.liftRow(reorder) } else { self.painter.reorder = nil }
        }
    }

    @discardableResult
    private func liftRow(_ reorder: Reorder) -> Bool {
        guard reorder.lift(at: reorder.slot.origin) else {
            painter.reorder = nil
            return false
        }
        cancelLongPress()
        cancelGlass()
        gesture = nil
        painter.pressed = nil
        endPress()
        release(at: pressedPoint)
        loom_host_redraw()
        return true
    }

    private func dragRow(to p: CGPoint) {
        guard let reorder = painter.reorder, gesture?.active != true else { return }
        if !reorder.drag.isActive { guard reorder.startsLift(at: p), liftRow(reorder) else { return } }
        guard reorder.drag.phase == .dragging else { return }
        guard reorder.reconcile(in: self) else {
            painter.reorder = nil
            loom_host_redraw()
            return
        }
        autoscroll(reorder, p)
        reorder.follow(p, at: clock.now)
        reorder.moveHole(under: p, in: self, at: clock.now)
    }

    private func autoscroll(_ reorder: Reorder, _ p: CGPoint) {
        guard let e = reorder.scroll else { return }
        let horizontal = reorder.drag.horizontal, past = Double(reorder.drag.autoscroll(at: p, in: window(e).bounds(CGRect(origin: .zero, size: e.frame.size))))
        let target = ScrollTarget(id: "reorder", axis: horizontal ? .horizontal : .vertical, offset: Double(horizontal ? e.scrollOffset.x : e.scrollOffset.y),
                                  maxOffset: Double(horizontal ? e.contentSize.width - e.frame.width : e.maxScrollOffset))
        var router = ScrollRouter()
        for step in router.route(chain: [target], dx: horizontal ? -past : 0, dy: horizontal ? 0 : -past, precise: false, time: clock.now).steps { apply(step, to: e) }
    }

    private func dropRow() -> Bool {
        guard let reorder = painter.reorder else { return false }
        guard reorder.drag.phase == .dragging else {
            cancelReorder()
            return false
        }
        let duration = reorder.drop(at: clock.now)
        guard duration > 0 else {
            landRow()
            return true
        }
        clock.schedule(duration) { [weak self, weak reorder] in
            if let self, let reorder, self.painter.reorder === reorder { self.landRow() }
        }
        return true
    }

    private func landRow() {
        guard let reorder = painter.reorder else { return }
        let moves = reorder.drag.hasMoved && reorder.reconcile(in: self)
        painter.reorder = nil
        reorder.finish(emit: moves)
        loom_host_redraw()
    }

    @discardableResult
    func cancelTextDrag() -> Bool {
        var cancelled = false
        for child in nested.values where child.cancelTextDrag() { cancelled = true }
        guard let drag = painter.textDrag else { return cancelled }
        painter.textDrag = nil
        drag.cancelScroll()
        guard drag.isActive else { return cancelled }
        loom_host_redraw()
        return true
    }

    private func lift(_ drag: TextDrag, at p: CGPoint) -> Bool {
        guard drag.lift(at: p) else { return false }
        cancelLongPress()
        endPress()
        (painter.pressed, painter.leftPress, pressedLink, travel) = (nil, nil, nil, nil)
        release(at: p)
        return true
    }

    private func takesDrop(_ e: Element) -> Bool {
        Field.takes(e) && !Field.takesKeys(e) && !Field.secret(e) && !e.style.disabled && (!e.style.declinesFocus || painter.field?.element === e)
    }

    private func aim(_ drag: TextDrag, at p: CGPoint, modifiers: UInt32, scrolls: Bool = true) {
        let old = drag.target?.field
        drag.leave(at: p, copying: modifiers & 4 != 0 || modifiers & 18 == 18)
        guard let (e, local) = hit(p, Self.interactive), takesDrop(e), !clears(e, at: local) else { return }
        let focused = painter.field.flatMap { $0.element === e ? $0 : nil }
        let kept = old.flatMap { $0.element === e && $0.edit.text == painter.texts.text(e) ? $0 : nil }
        let field = focused ?? kept ?? Field(e, texts: painter.texts, session: 0, since: clock.now)
        let shown = focused == nil && e.kind == .searchField ? nil : field
        let layout = FieldLayout(e, type, field: shown, texts: painter.texts)
        if scrolls, shown != nil, scroll(field, e, layout, by: TextDrag.pull(local, in: layout.area)) {
            drag.cancelScroll = clock.schedule(0.05) { [weak self, weak drag] in
                guard let self, let drag, self.painter.textDrag === drag else { return }
                self.aim(drag, at: p, modifiers: modifiers)
                loom_host_redraw()
            }
        }
        drag.aim(at: FieldLayout(e, type, field: shown, texts: painter.texts).spot(local), in: field)
    }

    private func drop(_ drag: TextDrag, at p: CGPoint, modifiers: UInt32) {
        aim(drag, at: p, modifiers: modifiers, scrolls: false)
        cancelTextDrag()
        guard let (field, spot) = drag.target, let e = field.element, drag.isCurrent(with: painter.field) else { return }
        if field === painter.field { settle(field) }
        let text = e.kind == .searchField ? LoomSingleLine.flattened(drag.text) : drag.text, moved = drag.moved(in: field)
        var edit = field.edit
        guard !refuses(text, in: field), edit.drop(text, at: spot.offset, moving: moved) else { return }
        painter.selection = nil
        focus(e, notify: false)
        guard let focused = painter.field, focused.element === e else { return }
        if focused !== field { (focused.shift, focused.scroll) = (field.shift, field.scroll) }
        edited(focused) { $0.drop(text, at: spot.offset, moving: moved) }
        onFieldSync?(focused, true)
    }

    private func click(_ drag: TextDrag) {
        cancelTextDrag()
        guard drag.isCurrent(with: painter.field) else { return }
        let field = drag.source
        field.place(drag.pressed)
        field.since = clock.now
        if field.element?.kind == .tokenField { reveal(field) }
        publish()
        onFieldSync?(field, true)
    }

    private func holdsSelection(_ field: Field, _ e: Element, at local: CGPoint) -> Bool {
        guard e.kind != .codeField, !Field.secret(e), !field.edit.selection.isEmpty else { return false }
        let layout = FieldLayout(e, type, field: field, texts: painter.texts)
        return layout.area.contains(local) && layout.rects(field.edit.selection).contains { $0.contains(local) }
    }

    @discardableResult
    func cancelReorder() -> Bool {
        var cancelled = false
        for child in nested.values where child.cancelReorder() { cancelled = true }
        if painter.tabs?.cancel(self) == true {
            loom_host_redraw()
            cancelled = true
        }
        guard let reorder = painter.reorder, !reorder.drag.isLanding else { return cancelled }
        painter.reorder = nil
        reorder.cancelHold?()
        guard reorder.drag.isActive else { return cancelled }
        reorder.revert(in: self)
        loom_host_redraw()
        return true
    }

    private func finishReorder() {
        guard painter.reorder?.drag.isLanding == true else { return _ = cancelReorder() }
        landRow()
        layOut()
    }

    func layOut() { relayout() }

    private func checkReorder() {
        guard let reorder = painter.reorder else { return }
        switch reorder.fate(isBusy: isBusy(reorder.row)) {
        case .goesOn: break
        case .reverts: cancelReorder()
        case .ends: painter.reorder = nil
        }
    }

    private func grab(at p: CGPoint) {
        guard let (e, local) = hit(p, Self.draggable), !yields(e, at: p) else { return }
        gesture = DragGesture(HeldView(e, in: runtime), at: p, grab: local, time: clock.now)
    }

    private func pull(to p: CGPoint, modifiers: UInt32) {
        guard var g = gesture, let e = g.follow(in: runtime), let action = e.style.onDrag else { return }
        g.sample(p, at: clock.now)
        g.active = g.active || g.moved(to: p, by: e.style.dragThreshold ?? dragThreshold)
        let values = g.active ? g.arguments(e, to: p, ended: false, time: clock.now, modifiers: Self.modifiers(modifiers)) : nil
        gesture = g
        guard let values else { return }
        cancelLongPress()
        if let reorder = painter.reorder, !reorder.drag.isActive {
            reorder.cancelHold?()
            painter.reorder = nil
        }
        painter.pressed = nil
        endPress()
        painter.followsPointer = true
        runtime.perform(action: action, on: e, arguments: values)
    }

    @discardableResult
    private func drop(at p: CGPoint, modifiers: UInt32) -> Bool {
        let held = gesture
        gesture = nil
        guard var g = held, let e = g.follow(in: runtime), let action = e.style.onDrag, g.active || ((e.style.dragThreshold ?? dragThreshold) == 0 && g.moved(to: p, by: 0)) else { return false }
        if g.last != p { g.sample(p, at: clock.now) }
        painter.followsPointer = false
        runtime.perform(action: action, on: e, arguments: g.arguments(e, to: p, ended: true, time: clock.now, modifiers: Self.modifiers(modifiers)))
        return true
    }

    private func yields(_ e: Element, at p: CGPoint, scrollOnly: Bool = false) -> Bool {
        e.style.yieldsToControls && e.isBelowControl(scrollOnly: scrollOnly, isInteractive: Self.interactive) { hit(p, $0)?.element }
    }

    var tooltip: (text: String, at: CGPoint)? {
        if let drag = painter.textDrag, drag.isActive { return (drag.label, placement.apply(drag.pointer)) }
        if let tip = tooltips.current(in: runtime.root) { return (tip.text, placement.apply(tip.at)) }
        return nested.values.lazy.compactMap(\.tooltip).first
    }

    func hideTooltips() {
        tooltips.dismiss()
        for child in nested.values { child.hideTooltips() }
    }

    private func enterChild(_ child: Screen, at p: CGPoint) {
        if hoveredChild !== child {
            exitChild(at: p)
            hover(nil, leavingAt: p)
            hoveredChild = child
        }
        childPointer = p
    }

    private func exitChild(at point: CGPoint?) {
        guard let child = hoveredChild else { return }
        hoveredChild = nil
        if let point, let host = child.hostElement, LoomLazyAnchor.isAttached(host, in: runtime) {
            child.exit(at: child.local(point))
        } else {
            child.exit()
        }
    }

    func exit(at point: CGPoint? = nil) {
        exitChild(at: point)
        endScrollRoute(.cancelled)
        scrollRouter.reset()
        titleWheel = TitleWheel()
        painter.presses.track(inside: false, at: clock.now)
        painter.leftPress = painter.pressed
        painter.ripples.end(at: clock.now)
        painter.swipes.lift(cancelled: true)
        hover(nil, leavingAt: point)
        if let menu = hostMenu {
            menu.leave()
            loom_host_redraw()
        }
    }

    var heldElement: Element? { gesture?.element ?? painter.pressed }

    func settlePress(endsScrub: Bool = true) {
        #if !os(Android)
        scenes?.cancelPress()
        #endif
        cancelLongPress()
        cancelTextDrag()
        cancelGlass()
        #if os(Linux) || os(Windows)
        cancelExternalGlassPresses()
        #endif
        cancelBody()
        painter.pressed = nil
        painter.swipes.open?.pressed = nil
        buttonPressCancelled = true
        endPress()
        endGlide()
        releaseBar()
        release(at: pressedPoint)
        if let held = gesture?.last { drop(at: held, modifiers: 0) }
        (drag, pressedSpoiler) = (nil, nil)
        (selecting, selectingText, selectionGrew, clearing) = (false, false, false, false)
        cancelReorder()
        let scrubbing = scrubbed?.element
        (scrubbed, painter.scrub, painter.leftPress) = (nil, nil, nil)
        if endsScrub, let scrubbing { scrub(scrubbing, "end", nil) }
        let child = pressedChild
        pressedChild = nil
        child?.settlePress(endsScrub: endsScrub)
    }

    func endPress() {
        painter.presses.end(at: clock.now)
        painter.ripples.end(at: clock.now)
    }

    private func cancelLongPress() {
        longPress?()
        longPress = nil
    }

    func down(_ p: CGPoint, button: UInt32, clicks: Int, modifiers: UInt32, keepingFocus: Bool? = nil) {
        cancelTextDrag()
        if button == 0 { pressedLink = nil }
        tooltips.dismiss()
        if let menu = painter.hostMenu {
            loom_host_redraw()
            buttonPressCancelled = true
            if menu.press(p) || button != 1 { return }
        }
        if let input = DocumentWindowInput(button: button, modifiers: modifiers) { announce(input, at: p) }
        if let menu = painter.menu {
            pressStart = p
            if menu.frame.contains(p) { painter.menu?.pressedInside = true }
            else {
                painter.menu = nil
                buttonPressCancelled = true
            }
            return loom_host_redraw()
        }
        guard parent != nil || CGRect(origin: .zero, size: size).contains(p) else { return }
        if button != 0, painter.reorder?.drag.phase == .dragging || painter.bar.isPressed || painter.tabs?.isHeld == true { return }
        finishReorder()
        cancelGlass()
        pressedAt = p
        menuPoint = p
        if button == 0, pressBar(at: p, jumps: modifiers & 4 != 0) { return }
        swipePress = button == 0 && pressSwipe(p)
        if swipePress { return }
        let keep = keepingFocus ?? preparePress(at: p, button: button)
        func resign() { if !keep { focus(nil) } }
        func startPress() {
            resign()
            press(at: p)
        }
        if button == 0 { _ = closeSwipes(except: pressedChild) }
        let target = button == 0 ? pressedChild : secondaryChild
        for other in nested.values where other !== target { other.blur(keepingFocus: keep) }
        if let target {
            resign()
            painter.selection = nil
            enterChild(target, at: p)
            return target.down(target.local(p), button: button, clicks: clicks, modifiers: modifiers, keepingFocus: keep)
        }
        exitChild(at: p)
        hover(p)
        if button == 1 { return menu(p) }
        if button == 2 { return pasteSelection(at: p) }
        guard button == 0 else { return }
        #if os(macOS)
        if modifiers & 2 != 0 { return menu(p) }
        #endif
        if startsLook(at: p, modifiers: modifiers) { return resign() }
        #if !os(Android)
        let takenByScene = modifiers & 2 == 0 && scenes?.press(at: p) == true
        #endif
        cancelLongPress()
        travel = nil
        buttonPressCancelled = false
        clearing = false
        (selectingText, selectionGrew) = (false, false)
        (painter.pressed, painter.leftPress) = (nil, nil)
        legendPress = nil
        endPress()
        release(at: pressedPoint)
        pressedPoint = p
        pressStart = p
        if let held = gesture?.last { drop(at: held, modifiers: modifiers) }
        #if !os(Android)
        if takenByScene {
            buttonPressCancelled = true
            pressedSpoiler = nil
            resign()
            return grab(at: p)
        }
        #endif
        if reachesBody(at: p) {
            press(at: p)
            if pressBody(at: p) { return loom_host_redraw() }
        }
        let control = pressTarget(p, Self.takesPressFirst)
        if control == nil, painter.tabs?.press(self, at: p) == true {
            press(at: p)
            return loom_host_redraw()
        }
        if clicks > 1, document.meta["tableRowPointerActivation"]?.isTruthy == true, pressTarget(p, Self.outranksText) == nil { return press(at: p) }
        pressedSpoiler = control == nil ? spoiler(at: p) : nil
        if pressedSpoiler != nil {
            painter.selection = nil
            return startPress()
        }
        pressedLink = control == nil ? link(at: p) : nil
        pressedTextAction = control == nil ? textActionHit(at: p) : nil
        let selects = select(p, clicks: clicks, extending: modifiers & 1 != 0)
        if !keep { textHost?.pressed(onText: selectingText || selectionGrew, extending: modifiers & 1 != 0) }
        if selects { return startPress() }
        if control == nil, !selectingText, link(at: p) == nil {
            grab(at: p)
            pressRow(at: p)
        }
        guard let (e, local) = control ?? pressTarget(p, Self.interactive) else {
            if !keep, !selectingText, pressedLink == nil, let field = inputNear(p) {
                if painter.field?.element !== field { focus(field) }
                return press(at: p)
            }
            startPress()
            return
        }
        if Field.takes(e), !Field.opens(e) { return }
        if Self.textKeepsPress, selectingText, painter.selection?.element !== e { return startPress() }
        if e.kind == .colorPicker {
            gesture = nil
            guard !e.style.disabled, let at = self.local(p, in: e) else { return }
            drag = e
            return change(e, .string(ColorPicker.of(e).press(at, in: e.layerFrame.size)))
        }
        if e.kind == .segments, !e.style.disabled, let control = painter.glassControl(e), let at = self.local(p, in: e) {
            focus(nil)
            gesture = nil
            painter.reorder?.cancelHold?()
            painter.reorder = nil
            segmenting = e
            control.press(at)
            return loom_host_redraw()
        }
        if e.kind == .timePicker {
            gesture = nil
            guard !keep || painter.timeEntry?.element === e else { return }
            return pick(e, local)
        }
        painter.pressed = e
        let lifted = liftToggle(e, p)
        if lifted, e.kind != .toggle {
            painter.reorder?.cancelHold?()
            painter.reorder = nil
        }
        if lifted || Field.takes(e) || [.slider, .stepSlider, .segments, .toggle, .chartPreview].contains(e.kind) { gesture = nil }
        clearing = clears(e, at: local)
        if clearing { return }
        if KeyEntry.holds(e) {
            let wasFocused = painter.field?.element === e
            guard !keep || wasFocused else { return }
            focus(e)
            selecting = true
            pressClicks = clicks
            return point("click", e, at: local, modifiers: modifiers, wasFocused: wasFocused)
        }
        if Field.takes(e) {
            pressedToken = token(e, at: local).map { ($0, keep && painter.field?.element !== e) }
            if pressedToken != nil { return }
            guard !keep || painter.field?.element === e else { return }
            focus(e, notify: false)
            if let field = painter.field, field.element === e {
                settle(field)
                if Self.textKeepsPress, clicks < 2, modifiers & 1 == 0, holdsSelection(field, e, at: local) {
                    painter.textDrag = TextDrag(field, spot(e, field, p), from: p)
                    return
                }
                pressClicks = clicks
                pressedWord = clicks > 1 ? field.unit(clicks, at: character(e, field, under: p)) : nil
                selecting = e.kind != .codeField
                if e.kind == .codeField {
                    pickCell(e, field, at: p)
                } else if let pressedWord {
                    field.edit.select(pressedWord)
                } else {
                    field.place(spot(e, field, p), extending: modifiers & 1 != 0)
                    field.since = clock.now
                }
                if e.kind == .tokenField { reveal(field) }
                publish()
                onFieldSync?(field, true)
            }
            return
        }
        startPress()
        if e.kind == .slider || e.kind == .stepSlider {
            if e.kind == .stepSlider, !painter.track(e).pressArea.contains(local) { return }
            if clicks == 2, !e.style.disabled, SeekBar.hasKnob(e) {
                change(e, .double(e.style.origin ?? e.style.minValue))
                return
            }
            drag = e
            scrubbed = nil
            if let slider = VerticalSlider(e) {
                knobGrab = nil
                #if !os(Android)
                if slider.length > 0, slider.knob(at: SliderBar.fraction(e), scale: painter.scale).contains(local) { knobGrab = p }
                #endif
                return
            }
            if SeekBar.takes(e) {
                startScrub(e)
                if !SeekBar.isLive(e), let at = self.local(p, in: e) {
                    painter.scrub = (e, fraction(e, at: at))
                    scrub(e, "move", nil)
                }
                return
            }
            if SeekBar.hasKnob(e) { startScrub(e) }
            slide(e, p)
            liftStep(e)
            return
        }
        if e.kind == .chartPreview {
            drag = e
            if let range = ChartState.of(e).press(at: local, in: e.frame.size, clicks: clicks) { choose(range, in: e) }
            return
        }
        travel = LoomPressTravel(from: p)
        pressChecksWindow = checksWindowPointer(e)
        if e.kind == .chartLegend, let press = pressLegend(e, local, at: p) {
            legendPress = press
            return press.waitForSolo { clock.schedule($0, $1) }
        }
        if e.kind == .segments, !e.style.disabled, let at = self.local(p, in: e) { painter.holdTitles(e, at: at) }
        if !selectingText, pressedLink == nil {
            painter.presses.begin(e, at: clock.now, reducesMotion: reducesMotion)
            painter.ripples.begin(e, at: self.local(p, in: e) ?? local, time: clock.now)
            if painter.pressed === e { pressGlass(e, p) }
        }
        if let action = e.style.onLongPress, !e.style.disabled, pressedLink == nil {
            longPress = clock.schedule(e.style.longPressDelay ?? 0.35) { [weak self, weak e] in
                guard let self, let e, self.painter.pressed === e, self.fieldIsVisible(e), !e.style.disabled, !self.isBusy(e), self.travel?.allowsLongPress(at: self.pressedPoint) == true,
                      !self.pressChecksWindow || self.windowPointerHit(e, at: self.pressedPoint) != nil else { return }
                self.painter.pressed = nil
                if e.style.longPressDelay != nil, self.painter.below(self.gesture?.element, e) { self.gesture?.active = true }
                self.runtime.perform(action: action, on: e, directInput: true)
            }
        }
        if e.style.tapOnPress, painter.pressed === e { activate(e, local, p, modifiers) }
    }

    var reducesMotion: Bool { fixture != nil || runtime.value(of: "env.reduceMotion")?.isTruthy == true || LoomStandardLibrary.reduceMotion }

    func up(_ p: CGPoint, button: UInt32, clicks: Int, modifiers: UInt32) {
        let actionOnPress = pressedTextAction
        if button == 0 { pressedTextAction = nil }
        let linkOnPress = pressedLink, dragged = travel?.isDrag == true
        if button == 0 { (pressedLink, travel) = (nil, nil) }
        if painter.bar.isPressed {
            guard button == 0 else { return }
            releaseBar()
            return hover(p)
        }
        painter.bar.isFrozen = false
        if button == 0, painter.presses.target != nil || painter.ripples.target != nil {
            endPress()
            loom_host_redraw()
        }
        if let menu = painter.hostMenu {
            menu.release(p)
            return loom_host_redraw()
        }
        if let menu = painter.menu {
            if menu.pressedInside || hypot(p.x - pressStart.x, p.y - pressStart.y) > 4, let command = menu.command(at: p) { choose(command) }
            return
        }
        if swipePress {
            swipePress = false
            if let e = painter.swipes.open?.element, let local = swipePoint(e, p) { painter.swipes.release(local) }
            return
        }
        if let child = button == 0 ? pressedChild : secondaryChild {
            if button == 0 { pressedChild = nil } else { secondaryChild = nil }
            child.up(child.local(p), button: button, clicks: clicks, modifiers: modifiers)
            if self.child(p) !== child { hoverAfterScroll(p) }
            return
        }
        cancelLongPress()
        if button == 0 { release(at: p) }
        if button == 0, let drag = painter.textDrag {
            guard !drag.isActive else {
                drop(drag, at: p, modifiers: modifiers)
                (selecting, selectingText) = (false, false)
                return hover(p)
            }
            click(drag)
        }
        if button == 0, painter.tabs?.release(self, at: p) == true { return loom_host_redraw() }
        if button == 0, releaseBody(at: p) {
            hover(p)
            return loom_host_redraw()
        }
        let toggle = painter.toggleDrag?.element
        if button == 0, releaseGlass(p, modifiers: modifiers) { return loom_host_redraw() }
        guard button == 0 else { return loom_host_redraw() }
        #if !os(Android)
        scenes?.release(at: p)
        #endif
        if let e = drag, e.kind == .colorPicker {
            drag = nil
            return change(e, .string(ColorPicker.of(e).hex))
        }
        if let e = drag, e.kind == .stepSlider { releaseStep(e) }
        let selectsText = Self.textKeepsPress && (selectingText || selectionGrew)
        offerSelection()
        selecting = false
        selectingText = false
        finishScrub(at: p)
        drag = nil
        loom_host_redraw()
        if let e = pressedSpoiler {
            pressedSpoiler = nil
            if spoiler(at: p) === e { uncover(e) }
            return
        }
        if let press = legendPress {
            legendPress = nil
            if buttonPressCancelled { press.cancel() } else { press.release(at: p) }
            painter.pressed = nil
        }
        let pressed = painter.pressed
        painter.pressed = nil
        if dropRow() { return }
        if drop(at: p, modifiers: modifiers) || buttonPressCancelled { return }
        if clearing {
            clearing = false
            if let (e, local) = hit(p, Self.interactive), e === pressed, clears(e, at: local) { cancelSearch(e) }
            return
        }
        if let actionOnPress {
            if clicks == 1, painter.selection?.range.isEmpty != false, let now = textActionHit(at: p), now.isSame(as: actionOnPress) { perform("tap", now) }
            return
        }
        if let (e, target) = linkOnPress {
            if clicks == 1, hypot(p.x - pressStart.x, p.y - pressStart.y) < 4, spoiler(at: p) == nil,
               let (now, current) = link(at: p), now === e, target.utf8.elementsEqual(current.utf8) { open(e, target) }
            return
        }
        if clicks == 2, !dragged, !selectsText, pressed.map(Self.keepsDoubleClick) != true, let (double, doubleLocal) = hit(p, { $0.style.onDoubleTap != nil && !$0.style.disabled }), let action = double.style.onDoubleTap {
            runtime.perform(action: action, on: double, arguments: [.double(Double(doubleLocal.x)), .double(Double(doubleLocal.y))], directInput: true)
        }
        if let e = pressed, e.kind == .tokenField {
            guard let (hit, keepsFocus) = pressedToken, let (_, local) = self.hit(p, { $0 === e }), let over = token(e, at: local), over.token.part == hit.token.part else { return }
            if hit.clears, over.clears { return remove(hit.token, from: e) }
            return keepsFocus ? () : choose(hit.token.part, of: e)
        }
        guard let e = pressed, !Field.takes(e), e.kind != .slider, e.kind != .stepSlider, e.kind != .chartPreview else { return }
        if e.kind == .segments {
            let picked = painter.releaseTitles(e, at: self.local(p, in: e))
            guard fieldIsVisible(e), !e.style.disabled, !e.style.tapOnPress, !isBusy(e), let picked else { return }
            return pick(e, picked)
        }
        if dragged, e.kind != .toggle, e.kind != .chartLegend { return }
        guard !e.style.tapOnPress, let local = pressChecksWindow ? windowPointerHit(e, at: p) : pressedHit(e, at: p) else { return }
        activate(e, local, p, modifiers, flipping: toggle.flatMap { painter.below(e, $0) ? $0 : nil })
    }

    private func offerSelection() {
        defer { selectionGrew = false }
        guard let offer = Self.offerSelection else { return }
        if selectingText || selectionGrew {
            if offersSelected, let selection = painter.selection, !selection.range.isEmpty { offer(selection.selected) }
        } else if !clearing, let field = painter.field, let e = field.element, e === painter.pressed, !Field.secret(e), !KeyEntry.holds(e), !field.edit.selection.isEmpty {
            offer(field.edit.selected)
        }
    }

    private func pasteSelection(at p: CGPoint) {
        guard let paste = Self.pasteSelection, let (e, local) = hit(p, Self.interactive), Field.takes(e), !e.style.disabled, !clears(e, at: local),
              !e.style.declinesFocus || painter.field?.element === e else { return }
        painter.selection = nil
        let wasFocused = painter.field?.element === e
        focus(e, notify: false)
        guard let field = painter.field, field.element === e else { return }
        if KeyEntry.holds(e) {
            pressClicks = 1
            point("click", e, at: local, modifiers: 0, wasFocused: wasFocused)
        } else {
            settle(field)
            if e.kind == .codeField { pickCell(e, field, at: p) } else { field.place(spot(e, field, p)) }
            field.since = clock.now
        }
        publish()
        onFieldSync?(field, true)
        paste()
    }

    private func scroll(_ field: Field, _ e: Element, _ layout: FieldLayout, by distance: CGPoint) -> Bool {
        let (scroll, shift) = (field.scroll, field.shift)
        func moved(_ offset: Double, by distance: CGFloat, limit: Double) -> Double { max(0, min(limit, offset + Double(min(max(distance, -24), 24)))) }
        if Field.multiline(e) {
            field.scroll = moved(scroll, by: distance.y, limit: layout.overflow)
        } else {
            field.shift = moved(shift, by: distance.x, limit: max(0, layout.textWidth + 2 - Double(layout.area.width)))
        }
        return (field.scroll, field.shift) != (scroll, shift)
    }

    private func select(in field: Field, _ e: Element, to p: CGPoint) {
        cancelDragScroll()
        guard let local = window(e).inverse?.apply(p) else { return }
        let layout = FieldLayout(e, type, field: field, texts: painter.texts), area = layout.area, shift = field.shift
        let shown = CGPoint(x: min(max(local.x, area.minX), area.maxX), y: min(max(local.y, area.minY), area.maxY))
        let scrolls = scroll(field, e, layout, by: CGPoint(x: local.x - shown.x, y: local.y - shown.y))
        let reached = window(e).apply(CGPoint(x: field.shift == shift ? local.x : shown.x, y: shown.y))
        if let word = pressedWord {
            let unit = field.unit(pressClicks, at: character(e, field, under: reached))
            field.edit.select(min(word.lowerBound, unit.lowerBound)..<max(word.upperBound, unit.upperBound), reversed: unit.lowerBound < word.lowerBound)
        } else {
            field.place(spot(e, field, reached), extending: true)
        }
        guard scrolls else {
            if area.contains(local) { reveal(field) }
            return
        }
        cancelDragScroll = clock.schedule(0.05) { [weak self, weak field] in
            guard let self, let field, self.painter.field === field, let e = field.element else { return }
            self.select(in: field, e, to: p)
        }
    }

    private func select(_ p: CGPoint, clicks: Int, extending: Bool) -> Bool {
        if let selected = painter.selection, !selected.range.isEmpty, let text = selected.element, let pressed = hit(p, Self.interactive)?.element,
           textHost?.keepsTextSelection(in: text, pressing: pressed) == true { return false }
        let found = hit(p) { takesText($0) || Self.interactive($0) }.flatMap { $0.element.style.selectable && Self.enabledText($0.element) ? $0 : nil }
        guard maySelect?() != false, let (e, local) = found, pressTarget(p, Self.outranksText) == nil else {
            painter.selection = nil
            return false
        }
        let placed = type.selectable(e)
        if extending, painter.selection?.element === e {
            pressedLink = nil
            painter.selection?.grow(to: placed.offset(local, under: false))
            selectionGrew = true
            return true
        }
        painter.selection = nil
        guard placed.covers(local) else { return false }
        let unit: TextSelection.Unit = clicks < 2 ? .character : clicks == 2 ? e.style.selectWhole ? .whole : .word : .paragraph
        let link = unit == .word ? type.marks(e, at: local, slop: 1).first { $0.link != nil } : nil
        painter.selection = link.map { TextSelection(e, placed.text, placed.span(of: $0), by: .word) }
            ?? TextSelection(e, placed.text, at: placed.offset(local, under: clicks > 1), by: unit)
        selectingText = true
        if clicks > 1 { pressedLink = nil }
        return clicks > 1
    }

    var selectedText: String? {
        if maySelect?() != false, let selection = painter.selection, !selection.range.isEmpty { return selection.selected }
        return nested.values.lazy.compactMap(\.selectedText).first
    }

    private var copyingScreen: Screen? {
        if textHost?.holdsHostedTextSelection == true || maySelect?() != false && painter.selection?.range.isEmpty == false { return self }
        return nested.values.lazy.compactMap(\.copyingScreen).first
    }

    private func copy(_ text: String, ofSelection: Bool) {
        if textHost?.takesCopy(text, ofSelection: ofSelection) != true, !text.isEmpty { _ = Self.copyVisible(text) }
    }

    private func inputNear(_ p: CGPoint) -> Element? {
        guard let e = hit(p, { _ in true })?.element, e !== runtime.root else { return nil }
        return LoomInputLookup.near(e) { Field.takes($0) && !$0.style.disabled && !isBusy($0) ? $0 : nil }
    }

    private func reachesBody(at p: CGPoint) -> Bool {
        guard painter.bodies != nil else { return false }
        let top = hit(runtime.root, p) { e, local in e.style.physics != .null || Self.interactive(e) || painter.paints(e, at: local, in: runtime.root) }
        guard let top else { return false }
        for e in Self.chain(top.element) {
            if Field.takes(e) || e.kind == .colorPicker || e.kind == .timePicker { return false }
            if e.style.physics != .null { return true }
        }
        return false
    }

    private func press(at p: CGPoint) {
        guard pressing == nil, let e = hit(p, { $0.style.onPress != nil && !$0.style.disabled })?.element, !yields(e, at: p) else { return }
        pressing = HeldView(e, in: runtime)
        press(e, true, at: p)
    }

    private func release(at p: CGPoint) {
        guard var held = pressing else { return }
        pressing = nil
        if let e = held.follow(in: runtime) { press(e, false, at: p) }
    }

    private func press(_ e: Element, _ pressed: Bool, at p: CGPoint) {
        guard let action = e.style.onPress else { return }
        let local = window(e).inverse?.apply(p) ?? .zero
        runtime.perform(action: action, on: e, arguments: [.bool(pressed), .double(Double(local.x)), .double(Double(local.y))], directInput: true)
    }

    func currentValue(_ style: ElementStyle) -> Double {
        guard let slot = style.binding, runtime.slots.indices.contains(Int(slot)) else { return style.value }
        return runtime.slots[Int(slot)].asDouble ?? 0
    }

    func pick(_ e: Element, _ index: Int) {
        hostActivation?(e)
        if Double(index) != currentValue(e.style).rounded(.towardZero) { change(e, .int(index)) }
        if let action = e.style.onTap { runtime.perform(action: action, on: e, arguments: [.int(index)], directInput: true) }
    }

    func activate(_ e: Element, _ local: CGPoint, _ p: CGPoint, _ modifiers: UInt32, turning side: Bool? = nil) {
        menuPoint = p
        let s = e.style
        if e.kind == .segments {
            if let at = self.local(p, in: e), let index = painter.segment(of: e, at: at) { pick(e, index) }
            return
        }
        if e.kind == .chartLegend, !s.disabled {
            if let ids = legendTarget(e).hitChip(at: local).flatMap(legendTarget(e).toggle) { showSeries(ids, in: e) }
            return
        }
        if e.kind == .chart, !s.disabled, zoomChart(e, local) { return }
        if e.kind == .pieChart, !s.disabled {
            if let id = PieChart.of(e).click(at: local), let action = s.onChange { runtime.perform(action: action, on: e, arguments: [.string(id)], directInput: true) }
            return loom_host_redraw()
        }
        hostActivation?(e)
        if e.kind == .toggle, !s.disabled, !setToggle(e, side ?? (currentValue(s) == 0)) { return }
        guard let action = s.onTap else { return }
        let arguments: [Value] = s.tapPoint ? [.double(Double(local.x)), .double(Double(local.y)), .double(Double(p.x)), .double(Double(p.y)), Self.modifiers(modifiers)] : []
        runtime.perform(action: action, on: e, arguments: arguments, directInput: true)
    }

    @discardableResult
    func setToggle(_ e: Element, _ on: Bool) -> Bool {
        let s = e.style, value = Value.bool(on)
        if s.binding != nil {
            runtime.writeBinding(e, value)
        } else if let action = s.onChange {
            runtime.perform(action: action, on: e, arguments: [value], directInput: true)
            return false
        }
        return true
    }

    private func legendTarget(_ e: Element) -> ChartLegendTarget {
        let legend = ChartLegend.of(e)
        return ChartLegendTarget(legend: legend, frames: legend.frames(type, width: e.frame.width))
    }

    private func pressLegend(_ e: Element, _ local: CGPoint, at p: CGPoint) -> ChartLegendPress? {
        ChartLegendPress(on: legendTarget(e), at: local, windowPoint: p, find: { [weak self, weak e] p in
            guard let self, let e, painter.pressed === e, fieldIsVisible(e), !e.style.disabled, !isBusy(e), let local = window(e).inverse?.apply(p) else { return nil }
            return (legendTarget(e), local)
        }, choose: { [weak self, weak e] ids in
            if let self, let e { showSeries(ids, in: e) }
        })
    }

    private func showSeries(_ ids: [String], in e: Element) {
        let choice = ChartChoice.series(in: e)
        if choice.movesSiblings {
            let near = ChartState.neighbours(e)
            for other in [near.chart, near.preview] { other.map(ChartState.of)?.select(ids) }
        }
        if choice.isReported { runtime.writeChartVisible(e, ids) }
    }

    private func slideChart(_ e: Element, _ p: CGPoint) {
        guard !e.style.disabled, !isBusy(e), let local = window(e).inverse?.apply(p), let range = ChartState.of(e).drag(to: local, in: e.frame.size) else { return }
        choose(range, in: e, dragging: true)
    }

    private func choose(_ range: ClosedRange<Double>, in e: Element, dragging: Bool = false) {
        let state = ChartState.of(e), chart = ChartState.neighbours(e).chart
        let choice = ChartChoice.range(in: e, chart: chart, showsPie: state.zoom != nil)
        state.select(range)
        if choice.movesSiblings { chart.map(ChartState.of)?.select(range, dragging: dragging) }
        if choice.isReported { runtime.writeChartRange(e, range) }
        loom_host_redraw()
    }

    private func zoomChart(_ e: Element, _ p: CGPoint) -> Bool {
        let state = ChartState.of(e), preview = ChartState.neighbours(e).preview.map(ChartState.of)
        switch state.click(at: p, in: e.frame.size) {
        case .none:
            return false
        case .closePie:
            state.leave()
            state.show(nil)
            preview?.show(nil)
        case .zoomOut:
            runtime.performChartZoomOut(e)
        case let .openPie(zoom):
            state.leave()
            state.show(zoom)
            preview?.show(zoom)
        case let .zoom(x, index):
            runtime.performChartZoom(e, x: x, index: index)
        }
        return true
    }

    func change(_ e: Element, _ value: Value) {
        if let slot = e.style.binding { runtime.set(slot: Int(slot), value) }
        if let action = e.style.onChange { runtime.perform(action: action, on: e, arguments: [value], directInput: true) }
        loom_host_redraw()
    }

    func dragFiles(to p: CGPoint?) {
        let under = p.flatMap { point in child(point) { Self.interactive($0) || drops.accepts($0) } }
        if draggedChild !== under { draggedChild?.dragFiles(to: nil) }
        draggedChild = under
        if let under, let p {
            under.files = files
            under.dragFiles(to: under.local(p))
        }
        drops.move(over: p.flatMap { hit($0, drops.accepts)?.element }, in: runtime)
        if p == nil { files = [] }
        loom_host_redraw()
    }

    @discardableResult
    func dropFiles(at p: CGPoint) -> Bool {
        dragFiles(to: p)
        var dropped = draggedChild.map { $0.dropFiles(at: $0.local(p)) } ?? false
        if !dropped { dropped = drops.drop(on: hit(p, drops.lands)?.element, in: runtime) }
        dragFiles(to: nil)
        return dropped
    }

    private func slide(_ e: Element, _ p: CGPoint) {
        guard !e.style.disabled, !isBusy(e), let local = local(p, in: e) else { return }
        if e.kind == .colorPicker {
            if let color = ColorPicker.of(e).drag(to: local, in: e.layerFrame.size) { change(e, .string(color)) }
            return
        }
        if e.kind == .stepSlider {
            slideStep(e, to: local)
            return loom_host_redraw()
        }
        let s = e.style, f = fraction(e, at: local), value = s.minValue + f * (s.maxValue - s.minValue)
        if SeekBar.takes(e) {
            let preview = scrubValue(e, at: local, trackFraction: f)
            if let hovered = scrubHover, hovered.element === e, hovered.value != preview {
                scrubHover = (e, preview)
                scrub(e, "hover", preview)
            }
            if SeekBar.isLive(e) { return change(e, .double(value)) }
            painter.scrub = (e, f)
            scrub(e, "move", preview)
            loom_host_redraw()
        } else if SeekBar.hasKnob(e) {
            change(e, .double(value))
        } else {
            step(e, to: value)
        }
    }

    func local(_ p: CGPoint, in e: Element) -> CGPoint? { layer(e).inverse?.apply(p) }

    private func fraction(_ e: Element, at local: CGPoint) -> Double {
        let s = e.style, fraction: CGFloat
        if SeekBar.isLinear(e) {
            fraction = SeekBar.geometry(e).fraction(atX: local.x, bounds: CGRect(origin: .zero, size: e.frame.size), scale: 1)
        } else if e.kind == .slider, s.vertical {
            fraction = SliderBar.fraction(e, atY: local.y, scale: max(1, painter.scale))
        } else {
            fraction = LoomSliderLayout.fraction(atX: local.x, width: e.layerFrame.width, knob: s.lineWidth == nil ? s.knob : nil)
        }
        return max(0, min(1, Double(fraction)))
    }

    private func scrubValue(_ e: Element, at local: CGPoint, trackFraction: Double) -> Double {
        let fraction: Double
        if SeekBar.usesControlWidth(e) {
            let width = e.frame.width
            fraction = width > 0 ? Double(max(0, min(1, local.x / width))) : 0
        } else {
            fraction = trackFraction
        }
        let s = e.style
        return s.minValue + fraction * (s.maxValue - s.minValue)
    }

    private func scrub(_ e: Element, _ phase: String, _ value: Double?) {
        guard let action = e.style.onScrub, !e.style.disabled else { return }
        runtime.perform(action: action, on: e, arguments: [.string(phase), value.map { .double($0) } ?? .null])
    }

    private func startScrub(_ e: Element) {
        guard let action = e.style.onScrub, !e.style.disabled else { return }
        scrubbed = (e, action)
        scrub(e, "start", nil)
    }

    private func finishScrub(at p: CGPoint) {
        let started = scrubbed
        scrubbed = nil
        painter.scrub = nil
        if let (e, action) = started, e.style.disabled || isBusy(e) {
            guard e.style.onScrub == action, fieldIsVisible(e) else { return }
            return runtime.perform(action: action, on: e, arguments: [.string("end"), .null])
        }
        guard let e = drag, !e.style.disabled, !isBusy(e), LoomLazyAnchor.isAttached(e, in: runtime), let local = local(p, in: e) else { return }
        if SeekBar.hasKnob(e) {
            slide(e, p)
            scrub(e, "end", nil)
        } else if SeekBar.takes(e) {
            let s = e.style
            scrub(e, "end", nil)
            change(e, .double(s.minValue + fraction(e, at: local) * (s.maxValue - s.minValue)))
            if SeekBar.isLinear(e) { scrub(e, "move", nil) }
        } else if let slider = VerticalSlider(e), knobGrab == nil, CGRect(origin: .zero, size: e.frame.size).contains(local) {
            let s = e.style, span = s.maxValue - s.minValue
            guard let f = slider.clicked(at: local.y, step: s.step, span: span) else { return step(e, to: s.minValue + fraction(e, at: local) * span) }
            change(e, .double(s.minValue + f * span))
        }
    }

    private func dragKnob(_ e: Element, to p: CGPoint) {
        guard let last = knobGrab, let from = local(last, in: e), let to = local(p, in: e) else { return }
        knobGrab = p
        nudge(e, by: from.y - to.y)
    }

    private func nudge(_ e: Element, by points: CGFloat) {
        guard accepts(e), let slider = VerticalSlider(e) else { return }
        let s = e.style, span = s.maxValue - s.minValue, value = currentValue(s)
        guard span > 0, let f = slider.nudged((value - s.minValue) / span, by: points) else { return }
        let next = s.minValue + f * span
        if next != value { change(e, .double(next)) }
    }

    private func hoverScrub(_ p: CGPoint?) -> Bool {
        guard runtime.scrubHandlers || scrubHover != nil else { return false }
        if let e = drag, SeekBar.takes(e) || SeekBar.hasKnob(e) { return false }
        let found = p.flatMap { hit($0) { $0.kind == .slider && $0.style.onScrub != nil && !$0.style.disabled } }
        var left = false
        if let old = scrubHover, old.element !== found?.element {
            scrubHover = nil
            scrub(old.element, "hover", nil)
            left = true
        }
        guard let p, let e = found?.element, let local = local(p, in: e) else { return left }
        let value = scrubValue(e, at: local, trackFraction: fraction(e, at: local))
        guard scrubHover?.value != value else { return left }
        scrubHover = (e, value)
        scrub(e, "hover", value)
        return true
    }

    func holdDelay(_ p: CGPoint) -> Double? {
        if painter.menu != nil || painter.hostMenu != nil { return nil }
        if let child = child(p) { return child.holdDelay(child.local(p)) }
        if !onLink(p), let e = hit(p, Self.interactive)?.element, e.style.onLongPress != nil, !e.style.disabled { return e.style.longPressDelay ?? 0.35 }
        guard let e = hit(p, { Self.opensMenu($0) || Field.takes($0) && !KeyEntry.holds($0) && !$0.style.disabled })?.element, Self.opensMenu(e), !yields(e, at: p) else { return nil }
        return 0.5
    }

    func hold(_ p: CGPoint) {
        if let child = child(p) { return child.hold(child.local(p)) }
        menuPoint = p
        guard !onLink(p), let e = hit(p, Self.interactive)?.element, let action = e.style.onLongPress, !e.style.disabled else { return menu(p) }
        runtime.perform(action: action, on: e, directInput: true)
        loom_host_redraw()
    }

    private func onLink(_ p: CGPoint) -> Bool {
        guard let (e, local) = hit(p, Self.enabledText) else { return false }
        return type.marks(e, at: local, slop: 1).contains { $0.link != nil }
    }

    private func menu(_ p: CGPoint) {
        if let hit = textActionHit(at: p) {
            if let e = hit.element, let selection = painter.selection, selection.element === e, let local = window(e).inverse?.apply(p),
               type.selectable(e).selectionRects(selection.range).contains(where: { $0.contains(local) }), textHost?.opensTextMenu(e, at: local, anywhere: copiesAnywhere(e)) == true { return hideTooltips() }
            return perform("menu", hit)
        }
        let occluder = document.meta["textInteractionOccluder"]?.asString ?? ""
        var covered = false
        let found = hit(p) { e in
            covered = covered || !e.style.id.isEmpty && e.style.id == occluder
            return Self.opensMenu(e) || Field.takes(e) && !KeyEntry.holds(e) && !e.style.disabled || !covered && offersCopy(e)
        }
        guard var (e, local) = found, !yields(e, at: p) else { return }
        if e.kind == .text, !Self.opensMenu(e) {
            if openCopyMenu(e, local, p) { return }
            guard let owner = Self.chain(e).first(where: Self.opensMenu) else { return }
            (e, local) = (owner, window(owner).inverse?.apply(p) ?? .zero)
        }
        guard let action = e.style.onMenu else { return editMenu(e, p) }
        showMenu(e, action, local, p)
    }

    func openFocusedMenu() {
        hideTooltips()
        guard painter.menu == nil, painter.hostMenu == nil else { return }
        if let child = keyboardChild { return child.openFocusedMenu() }
        guard let e = painter.field?.element ?? painter.timeEntry?.element ?? focused, !isBusy(e) else { return }
        if let field = painter.field, !KeyEntry.holds(e), !e.style.disabled, !Self.opensMenu(e) {
            guard let caret = caret(field.session, field.edit.caret..<field.edit.caret), let p = placement.inverse?.apply(CGPoint(x: caret.minX, y: caret.maxY)) else { return }
            return editMenu(e, p, placing: false)
        }
        let p = layer(e).apply(CGPoint(x: e.layerFrame.width / 2, y: e.layerFrame.height / 2))
        guard let owner = Self.chain(e).first(where: Self.opensMenu), let action = owner.style.onMenu, !isBusy(owner), !yields(owner, at: p),
              let local = window(owner).inverse?.apply(p) else { return }
        showMenu(owner, action, local, p)
    }

    func showMenu(_ e: Element, _ action: Int32, _ local: CGPoint, _ p: CGPoint) {
        menuPoint = p
        var arguments: [Value] = []
        if e.style.menuPoint {
            let at = e.kind == .segments ? self.local(p, in: e) : nil
            let segment = at.flatMap { at in painter.segmentFrames(of: e).firstIndex { at.x >= $0.minX && at.x < $0.maxX } }
            arguments = [.double(Double(local.x)), .double(Double(local.y)), .double(Double(p.x)), .double(Double(p.y)), .int(segment ?? -1)]
        }
        runtime.perform(action: action, on: e, arguments: arguments, directInput: true)
        loom_host_redraw()
    }

    private func copiesAnywhere(_ e: Element) -> Bool {
        if e.style.onLink != nil { return true }
        return type.content(e).hasLinks && Self.chain(e).contains { $0.style.onLink != nil }
    }

    private func offersCopy(_ e: Element) -> Bool { maySelect?() != false && e.kind == .text && e.style.secretText.isEmpty && (e.style.selectable || copiesAnywhere(e)) }

    private func openCopyMenu(_ e: Element, _ local: CGPoint, _ p: CGPoint) -> Bool {
        let placed = type.selectable(e), marks = type.marks(e, at: local, slop: 1), area = placed.area
        guard local.x >= area.minX, local.x <= area.maxX, local.y >= area.minY, local.y <= area.maxY,
              !marks.contains(where: { $0.spoiler && $0.shown == 0 }) else { return false }
        if let opened = textHost?.opensTextMenu(e, at: local, anywhere: copiesAnywhere(e)) {
            if opened { hideTooltips() }
            return opened
        }
        let link = marks.first { $0.link != nil }
        var range: Range<Int>?
        if let selection = painter.selection, selection.element === e, !selection.range.isEmpty, selection.text == placed.text {
            range = selection.range
        } else if let link {
            range = placed.span(of: link)
        } else if copiesAnywhere(e) {
            let word = TextSelection.span(placed.text, placed.offset(local, under: true), .word)
            range = placed.covers(local) && !TextSelection.part(placed.text, word).allSatisfy(\.isWhitespace) ? word : nil
        } else {
            return false
        }
        hideTooltips()
        if e.style.selectable, let range, !range.isEmpty { painter.selection = TextSelection(e, placed.text, range) }
        pressStart = p
        painter.menu = EditMenu(at: p, copying: link?.link ?? range.map { TextSelection.part(placed.text, $0) } ?? placed.text, link: link != nil, in: size)
        loom_host_redraw()
        return true
    }

    private func editMenu(_ e: Element, _ p: CGPoint, placing: Bool = true) {
        hideTooltips()
        painter.selection = nil
        focus(e, notify: false)
        guard let field = painter.field, field.element === e else { return }
        settle(field)
        if e.kind == .codeField {
            if placing { pickCell(e, field, at: p) }
        } else if placing, !field.edit.selection.contains(character(e, field, under: p)) {
            field.place(spot(e, field, p))
        }
        onFieldSync?(field, true)
        let edit = field.edit
        var enabled: Set<EditMenu.Command> = [.paste]
        if edit.revertible { enabled.insert(.undo) }
        if edit.canRedo { enabled.insert(.redo) }
        if !edit.selection.isEmpty { enabled.formUnion(Field.secret(e) ? [.delete] : [.cut, .copy, .delete]) }
        if edit.selection.count < edit.length { enabled.insert(.selectAll) }
        if e.kind == .codeField { enabled = [.paste] }
        pressStart = p
        #if os(Linux) || os(Windows)
        let over = placing && e.kind != .codeField ? character(e, field, under: p) : edit.caret
        painter.menu = spellingMenu(field, over: over, at: p, enabled: enabled) ?? EditMenu(at: p, enabled: enabled, in: size)
        #else
        painter.menu = EditMenu(at: p, enabled: enabled, in: size)
        #endif
        publish()
        loom_host_redraw()
    }

    func choose(_ command: EditMenu.Command) {
        let copied = painter.menu?.copied
        #if os(Linux) || os(Windows)
        let misspelling = painter.menu?.misspelling
        #endif
        painter.menu = nil
        loom_host_redraw()
        if let copied { return copy(copied, ofSelection: painter.selection?.selected == copied) }
        #if os(Linux) || os(Windows)
        if let misspelling, choose(command, for: misspelling) { return }
        #endif
        switch command {
        case .undo: key("z", modifiers: 0)
        case .redo: key("z", modifiers: 1)
        case .cut: key("x", modifiers: 0)
        case .copy, .copyLink: key("c", modifiers: 0)
        case .paste: loom_host_paste()
        case .delete: key("delete", modifiers: 0)
        case .selectAll: key("a", modifiers: 0)
        case .guess, .noGuesses, .ignoreSpelling, .learnSpelling: break
        }
    }

    @discardableResult
    func scroll(_ p: CGPoint, dx: Double, dy: Double, precise: Bool, isHeldBack: Bool = false, modifiers: UInt32 = 0) -> Bool {
        if !isHeldBack { announce(.wheel(dx: dx, dy: dy, precise: precise, momentum: false), at: p) }
        tooltips.dismiss()
        endGlide()
        scrollModifiers = modifiers
        if precise { painter.swipes.noteWheel(within: scrollRouter.gestureTimeout) }
        if let menu = painter.hostMenu {
            menu.scroll(p, dy: dy)
            loom_host_redraw()
            return true
        }
        if painter.menu != nil { return true }
        var dy = dy
        if precise, let rest = pullEdge(p, dx: dx, dy: dy) {
            guard rest != 0 else { return false }
            dy = rest
        }
        if painter.swipes.tracks, swipe(p, dx: dx, dy: dy, precise: precise) { return true }
        var topHit: (element: Element, local: CGPoint)?
        var actionHit: (element: Element, local: CGPoint)?
        var container: Element?
        var input: Element?
        var inputIsCovered = false
        func collectTargets(_ e: Element, _: CGPoint) -> Bool {
            if container == nil, e.kind == .scroll || e.kind == .hscroll { container = e }
            if input == nil, Field.takes(e) { input = e }
            return container != nil && input != nil
        }
        let needsTop = runtime.hasSwallowsScroll || runtime.hasBlocksPaging
        _ = hit(runtime.root, p) { e, local in
            if needsTop, topHit == nil { topHit = (e, local) }
            if input == nil, Field.takes(e) { inputIsCovered = container != nil || actionHit.map { !isBusy($0.element) } == true }
            if actionHit == nil, e.style.onScroll != nil && !e.style.disabled { actionHit = (e, local) }
            let found = collectTargets(e, local)
            return (!needsTop || topHit != nil) && actionHit != nil && found
        }
        let handler = actionHit.flatMap { isBusy($0.element) ? nil : $0 }
        let top = topHit.flatMap { isBusy($0.element) ? nil : $0.element }
        let swallower = top.flatMap { Self.chain($0).first { $0.style.swallowsScroll } }
        let tokens = input.flatMap { e -> Element? in
            guard e.kind == .tokenField, !inputIsCovered, !e.style.disabled, !isBusy(e), e.maxScrollOffset > 0, dy != 0, abs(dy) >= abs(dx) else { return nil }
            return swallower == nil || Self.chain(e).contains { $0 === swallower } ? e : nil
        }
        let under = child(p)
        let pointerChanged = hoveredChild !== under || (under == nil ? pointer != p : childPointer != p)
        if let child = under { enterChild(child, at: p) }
        var passed: [Screen] = []
        while let child = child(p, stoppingAt: { Self.interactive($0) || Self.draggable($0) || Self.scrollable($0) || $0 === handler?.element }, under: passed),
              swallower == nil || child.hostElement.map({ painter.below(swallower, $0) }) == true {
            if child.scroll(child.local(p), dx: dx, dy: dy, precise: precise, modifiers: modifiers) || child.passesToHost(child.local(p), HostWheel(dx: dx, dy: dy, precise: precise)) {
                glideOwner = GlideOwner(screen: child)
                return true
            }
            guard child.passesThroughNonInteractive else { break }
            passed.append(child)
        }
        if tokens == nil, swallower != nil {
            if pointerChanged { hoverAfterScroll(p) }
            return true
        }
        let receiver = tokens == nil ? handler.flatMap { yields($0.element, at: p, scrollOnly: true) ? nil : $0.element } : nil
        if let e = scrollView(receiver, at: p, dx: dx, dy: dy, precise: precise) {
            glideOwner = GlideOwner(e, .action)
            hoverAfterScroll(p)
            return true
        }
        if let e = tokens {
            let offset = GlideOwner.step(Double(e.scrollOffset.y), Double(e.maxScrollOffset), by: dy).offset
            apply(ScrollStep(targetID: "", axis: .vertical, newOffset: offset, consumed: 0), to: e)
            glideOwner = GlideOwner(e, .scroll)
            hoverAfterScroll(p)
            return true
        }
        let row = painter.swipes.open?.element
        let offset = row.map(painter.swipes.offset)
        if swipe(p, dx: dx, dy: dy, precise: precise) { return true }
        #if !os(Android)
        if let e = hit(p, { $0.kind == .slider && $0.style.vertical && Self.interactive($0) })?.element {
            nudge(e, by: CGFloat(precise ? dy : dy / Self.wheelLineHeight))
            if pointerChanged { hoverAfterScroll(p) }
            return true
        }
        #endif
        if let row, offset != painter.swipes.offset(row) {
            container = nil
            input = nil
            _ = hit(runtime.root, p, collectTargets)
        }
        var blocksPaging = topHit.map { Self.chain($0.element).contains { $0.style.blocksPaging } } ?? false
        var targets: [ScrollTarget] = []
        var elements: [String: Element] = [:]
        let turnsPages = !LoomWheelGuard.holdsPages(under: top)
        var node = container
        while let e = node {
            if e.kind == .scroll {
                let id = String(describing: ObjectIdentifier(e))
                targets.append(ScrollTarget(id: id, axis: .vertical, offset: Double(e.scrollOffset.y), maxOffset: Double(max(0, e.maxScrollOffset))))
                elements[id] = e
            } else if e.kind == .hscroll, !e.isPager || (turnsPages || pageSwipes[ObjectIdentifier(e)] != nil) && !e.style.disabled {
                let id = String(describing: ObjectIdentifier(e))
                if e.isPager, blocksPaging, !scrollRouter.isOwned(by: id, at: clock.now) {
                    node = e.parent
                    continue
                }
                var target = ScrollTarget(id: id, axis: .horizontal, offset: Double(e.scrollOffset.x), maxOffset: Double(max(0, e.contentSize.width - e.frame.width)))
                target.mapsVerticalWheel = !e.isPager && (!e.style.stripWheel || !precise && e.passingWheelDistance(CGFloat(dy)) != nil)
                target.mirrorsVerticalWheel = e.style.stripPassesWheel && e.rightToLeft
                if !e.isPager, target.maxOffset > 0 { blocksPaging = true }
                targets.append(target)
                elements[id] = e
            }
            node = e.parent
        }
        let continues = elements.contains { id, e in pageSwipes[ObjectIdentifier(e)] != nil || scrollRouter.ownerID == id && scrollRouter.isLocked(at: clock.now) }
        let titles = !continues && (abs(dx) > abs(dy) || precise) ? hit(p, painter.scrollsTitles)?.element : nil
        var dx = dx, turnsTitles = false
        if precise, Self.reportsLift, !isHeldBack, let titles {
            guard let move = titleWheel.move(titles, dx: dx, dy: dy, at: p, time: clock.now, timeout: scrollRouter.gestureTimeout) else {
                if pointerChanged { hoverAfterScroll(p) }
                return true
            }
            turnsTitles = move.axis == .horizontal
            (dx, dy) = turnsTitles ? (Double(move.distance), 0) : (0, Double(move.distance))
        }
        if let titles {
            let id = String(describing: ObjectIdentifier(titles)), limit = Double(painter.segmentsLayout(titles).limit), offset = Double(painter.strip(titles).offset)
            targets.removeAll { $0.axis == .horizontal }
            targets.insert(ScrollTarget(id: id, axis: .horizontal, offset: titles.rightToLeft ? limit - offset : offset, maxOffset: limit), at: 0)
            elements[id] = titles
        }
        let firstField = input.flatMap { !isBusy($0) ? $0 : nil }
        let editor = painter.field.flatMap { field in
            field.element.flatMap { e -> (field: Field, id: String, overflow: Double)? in
                guard Field.multiline(e), firstField === e else { return nil }
                return (field, String(describing: ObjectIdentifier(e)), FieldLayout(e, type, field: field, texts: painter.texts).overflow)
            }
        }
        if let editor, editor.overflow > 0 {
            targets.insert(ScrollTarget(id: editor.id, axis: .vertical, offset: min(editor.field.scroll, editor.overflow), maxOffset: editor.overflow), at: 0)
        }
        let result = scrollRouter.route(chain: targets, dx: dx, dy: dy, precise: precise, time: clock.now)
        for step in result.steps {
            if let editor, step.targetID == editor.id {
                editor.field.scroll = step.newOffset
                continue
            }
            guard let e = elements[step.targetID] else { continue }
            if e === titles {
                let offset = CGFloat(step.newOffset)
                painter.scrollTitles(e, to: e.rightToLeft ? painter.segmentsLayout(e).limit - offset : offset)
                continue
            }
            scrollLive(step, on: e, precise: precise)
        }
        let moved = result.steps.last?.targetID ?? scrollRouter.ownerID
        glideOwner = GlideOwner(of: moved, in: elements, field: editor?.id == moved ? editor?.field : nil)
        if precise, parent == nil, result.lockedAxis == .vertical, abs(result.unconsumed) > ElasticEdge.smallestPull { stretchEdge(p, by: -result.unconsumed) }
        if !result.steps.isEmpty || (parent == nil && pointerChanged) { hoverAfterScroll(p) }
        return turnsTitles || !result.steps.isEmpty
    }

    func hoverAfterScroll(_ p: CGPoint) {
        guard parent == nil || parent?.hoveredChild === self else { return }
        if let child = child(p) {
            enterChild(child, at: p)
            child.hoverAfterScroll(child.local(p))
        } else {
            exitChild(at: p)
            hover(p)
        }
    }

    func apply(_ step: ScrollStep, to e: Element, fromAction: Bool = false) {
        if !fromAction { scrollActions.cancel(e) }
        slides[ObjectIdentifier(e)] = nil
        _ = e.takeRevealAnimation()
        if step.axis == .vertical {
            e.scrollOffset.y = CGFloat(step.newOffset)
            e.sticksToBottom = e.scrollOffset.y >= e.maxScrollOffset - 0.5
            painter.scrolled = (e, clock.now)
        } else if e.isPager {
            swipe(e, to: CGFloat(step.newOffset))
        } else {
            e.scrollOffset.x = CGFloat(step.newOffset)
        }
    }

    var bar: ScrollBar { painter.bar }

    func indicator(_ e: Element) -> Double { painter.indicator(e) }

    private func showBar(_ hits: ScrollBar.Hits) -> Bool {
        if painter.bar.isPressed { return true }
        let found = painter.bar.target(hits, in: self)?.track.element
        if let old = painter.bar.show(found) { painter.scrolled = (old, clock.now) }
        return found != nil
    }

    private func pressBar(at p: CGPoint, jumps: Bool) -> Bool {
        guard let (e, offset) = painter.bar.press(at: p, jumps: jumps, in: self) else { return false }
        scrollActions.cancel(e)
        _ = closeSwipes()
        cancelLongPress()
        (pressedChild, painter.pressed, drag, swipePress, selecting, selectingText) = (nil, nil, nil, false, false, false)
        exitChild(at: p)
        _ = painter.bar.show(e)
        hover(p)
        if offset != e.scrollOffset.y { moveBar(e, to: offset) }
        return true
    }

    private func moveBar(_ e: Element, to offset: CGFloat) {
        apply(ScrollStep(targetID: "bar", axis: .vertical, newOffset: Double(offset), consumed: Double(offset - e.scrollOffset.y)), to: e)
        loom_host_redraw()
    }

    private func followBar() -> Bool {
        guard let e = painter.bar.held else { return false }
        guard fieldIsVisible(e), !isBusy(e), ScrollBar.Track(e) != nil, let at = window(e).inverse?.apply(painter.bar.pointer) else {
            painter.bar.letGo()
            return false
        }
        guard let offset = painter.bar.offset(at: at.y) else { return false }
        moveBar(e, to: offset)
        return true
    }

    private func releaseBar() {
        for child in nested.values { child.releaseBar() }
        if painter.bar.isPressed { painter.bar.release() }
    }

    enum Pinch: UInt32 {
        case began, changed, ended, cancelled
        var isLast: Bool { self == .ended || self == .cancelled }
    }

    func cancelPinch() {
        if let child = pinchedChild {
            pinchedChild = nil
            child.cancelPinch()
        } else if pinched != nil || hostIsPinched {
            pinch(pinchPoint, by: 0, .cancelled)
        }
    }

    func pinch(_ p: CGPoint, by magnification: Double, _ phase: Pinch) {
        if phase == .began {
            pinchedChild = pointerMagnifier == nil ? child(p) : pressedChild
            hostIsPinched = pinchedChild == nil && hostPinch != nil
        }
        let child = pinchedChild, reachesHost = hostIsPinched
        if phase.isLast { (pinchedChild, hostIsPinched) = (nil, false) }
        if let child { return child.pinch(child.local(p), by: magnification, phase) }
        pinchPoint = p
        if let hostPinch {
            if reachesHost { hostPinch(p, magnification, phase) }
        } else {
            magnify(p, by: magnification, phase)
        }
    }

    @discardableResult
    func magnify(_ p: CGPoint, by magnification: Double, _ phase: Pinch) -> Bool {
        if phase == .began { pinched = (pressedChild == nil ? pointerMagnifier : nil) ?? (runtime.pinchHandlers ? magnified(at: p) : nil) }
        let target = pinched
        if phase.isLast { pinched = nil }
        guard let e = target, let action = e.style.onMagnify, let local = window(e).inverse?.apply(p) else { return false }
        painter.followsPointer = true
        runtime.perform(action: action, on: e, arguments: [.double(magnification), .bool(phase.isLast), .double(logicalX(local.x, in: e)), .double(Double(local.y)), .bool(phase == .cancelled)])
        loom_host_redraw()
        return true
    }

    private var pointerMagnifier: Element? {
        if let pressedChild {
            guard nested.values.contains(where: { $0 === pressedChild }) else { return nil }
            return pressedChild.pointerMagnifier
        }
        for var held in [gesture?.view, pressing].compactMap({ $0 }) {
            if let e = held.follow(in: runtime), !e.style.disabled, !isBusy(e), e.style.onMagnify != nil { return e }
        }
        return nil
    }

    private func magnified(at p: CGPoint) -> Element? {
        guard let e = hit(p, { $0.style.onMagnify != nil && !$0.style.disabled })?.element, !yields(e, at: p) else { return nil }
        return e
    }

    private func layout(in viewport: CGSize) -> Element {
        let rows = session.rowGeneration, root = session.layout(in: viewport)
        if rows != session.rowGeneration { rowsChanged?() }
        syncInputs()
        return root
    }

    private func syncInputs() {
        if let field = painter.field, !field.ownsInput || !fieldIsVisible(field.element) { focus(nil) }
        guard shown else { return }
        for (name, text) in pendingFieldText {
            guard let key = textKey(name) else { continue }
            pendingFieldText[name] = nil
            setText(key, text)
        }
        #if os(Linux) || os(Windows)
        guard !secretInputs.isEmpty else { return }
        let nested = refreshingInputs
        refreshingInputs = true
        defer { refreshingInputs = nested }
        var count: Int
        repeat {
            count = secretInputs.count
            for (name, input) in secretInputs where secretInputs[name] === input { input.refresh(canAttach: !nested) }
        } while secretInputs.count != count
        #endif
    }

    func relayout() { _ = layout(in: size) }

    func firePage(_ pager: Element, position: CGFloat, animated: Bool) {
        guard let action = pager.style.onPage else { return }
        runtime.perform(action: action, on: pager, arguments: [.double(Double(position)), .bool(animated)])
    }

    private static func chain(_ e: Element) -> UnfoldFirstSequence<Element> { sequence(first: e) { $0.parent } }

    func window(_ e: Element) -> Affine { place(painter.pose(e), of: e) }

    func layer(_ e: Element) -> Affine { place(painter.layer(e), of: e) }

    func stableWindow(_ e: Element) -> Affine {
        let center = CGPoint(x: e.frame.width / 2, y: e.frame.height / 2)
        return place(painter.pose(e, stableAnchor: center), of: e, stableAnchor: center)
    }

    func stableLayer(_ e: Element) -> Affine {
        let center = CGPoint(x: e.layerFrame.width / 2, y: e.layerFrame.height / 2)
        return place(painter.layer(e, stableAnchor: center), of: e, stableAnchor: center)
    }

    func surroundings(of e: Element) -> Affine { place(Affine(), of: e) }

    private func place(_ own: Affine, of e: Element, stableAnchor: CGPoint? = nil) -> Affine {
        var pose = own, child = e
        while let x = child.parent {
            pose = pose.pinned(child, in: x).inside(x, painter.bodies)
            if !x.kind.isTransparent {
                let anchor = stableAnchor.map { pose.apply($0) }
                pose = pose.then(painter.pose(x, stableAnchor: anchor))
            }
            child = x
        }
        return pose
    }

    func logicalX(_ x: CGFloat, in e: Element) -> Double {
        Double(e.rightToLeft && !window(e).isMirrored ? e.frame.width - x : x)
    }

    private func pick(_ e: Element, _ local: CGPoint) {
        if !e.style.disabled, let index = TimeLayout(e, type).field(at: local) { focus(e, field: index) }
    }

    private func focus(_ e: Element, field index: Int) {
        if painter.timeEntry?.element !== e { top.releaseKeys() }
        if let entry = painter.timeEntry, entry.element === e { return entry.select(index) }
        focus(nil)
        painter.timeEntry = TimeEntry(e, index: index, session: Self.nextSession())
        nameFocusedField(e)
        publish()
    }

    private func nameFocusedField(_ e: Element?) {
        hostFocus?(e)
        guard let slot = focusedFieldSlot else { return }
        runtime.set(slot: slot, .string(e.flatMap(LoomFocusTraversal.fieldId) ?? ""))
    }

    func isShown(_ e: Element) -> Bool {
        let path = Array(sequence(first: e) { $0.parent })
        return path.last === runtime.root && !path.contains { $0.style.hidden } && !e.isInactiveAlternative
    }

    static func nextSession() -> UInt32 {
        sessions = sessions == .max ? 1 : sessions + 1
        return sessions
    }

    private func reportFocus(_ e: Element, focused: Bool, responder: Bool) {
        guard let action = e.style.onFocus else { return }
        runtime.perform(action: action, on: e, arguments: [.bool(focused), .bool(responder), .bool(true)])
    }

    private func focus(_ e: Element?, notify: Bool = true) {
        if focused != nil {
            focused = nil
            loom_host_redraw()
        }
        if painter.timeEntry != nil {
            painter.timeEntry = nil
            nameFocusedField(nil)
            publish()
            loom_host_redraw()
        }
        if let e, painter.field?.element !== e { top.releaseKeys() }
        guard e == nil ? painter.field != nil : painter.field?.element !== e else { return }
        composed = nil
        painter.menu = nil
        if let old = painter.field {
            painter.field = nil
            if old.editor.endSession().committed { save(old) }
            takeBoundText(old)
            painter.texts.keepSearch(old, in: runtime)
            #if os(Linux) || os(Windows)
            painter.leave(old)
            #endif
            nameFocusedField(nil)
            if let element = old.element, KeyEntry.holds(element) { report(element, KeyEntry.focus(false), directInput: false) }
            if let element = old.element { reportFocus(element, focused: painter.texts.search(element) != nil, responder: false) }
            if painter.field != nil || painter.timeEntry != nil { return }
        }
        painter.field = e.map { Field($0, texts: painter.texts, session: Self.nextSession(), since: clock.now) }
        if let e, let field = painter.field, e.kind == .codeField {
            takeBoundText(field)
            change(e, field) { $0.focused = $0.restingFocus }
        }
        if let e {
            painter.texts.forgetSearch(e)
            nameFocusedField(e)
        }
        if let e, KeyEntry.holds(e) { report(e, KeyEntry.focus(true), directInput: false) }
        if let e { reportFocus(e, focused: true, responder: true) }
        publish()
        if notify { onFieldSync?(painter.field, true) }
        loom_host_redraw()
    }

    private func report(_ e: Element, _ record: Value, directInput: Bool = true) {
        if let action = e.style.onChange { runtime.perform(action: action, on: e, arguments: [record], directInput: directInput) }
    }

    func layoutChanges() {
        guard runtime.hasPendingChanges else { return }
        keepElements()
        _ = layout(in: size)
    }

    private func settleEntry(_ e: Element) -> Bool {
        layoutChanges()
        return fieldIsVisible(e)
    }

    private func accepts(_ e: Element) -> Bool { settleEntry(e) && !e.style.disabled && !isBusy(e) }

    private func enter(_ e: Element, _ record: Value) {
        if accepts(e) { report(e, record) }
        loom_host_redraw()
    }

    private func point(_ kind: String, _ e: Element, at local: CGPoint, modifiers: UInt32, wasFocused: Bool) {
        enter(e, KeyEntry.pointer(kind, at: local, clicks: pressClicks, modifiers: modifiers, wasFocused: wasFocused))
    }

    private func entryKey(_ name: String, _ e: Element, modifiers: UInt32) {
        switch name {
        case "escape": focus(nil)
        case "enter": if accepts(e) { submit(e, e.style.text) }
        case "c", "x":
            guard name == "c" ? settleEntry(e) : accepts(e) else { return }
            let selected = KeyEntry(e).selected
            guard !selected.isEmpty, Self.copy(selected) else { return }
            if name == "x" { enter(e, KeyEntry.command("cut")) }
        default: if let command = KeyEntry.command(name, modifiers: modifiers) { enter(e, command) }
        }
    }

    private func imeEntry(_ session: UInt64) -> Element? {
        guard let field = painter.field, field.editor.sessionID == session else { return nil }
        return field.element.flatMap { KeyEntry.holds($0) ? $0 : nil }
    }

    private func imeEnter(_ e: Element, _ records: [Value]) -> Bool {
        composed = nil
        for record in records { enter(e, record) }
        onFieldSync?(painter.field, false)
        return true
    }

    private static let imeKeys: [UInt32: String] = [101: "backspace", 102: "delete", 103: "left", 104: "right", 105: "home", 106: "end", 107: "tab", 108: "tab"]

    private func imeAct(_ action: UInt32, _ e: Element) -> Bool {
        switch action {
        case 2, 3, 4, 6, 100:
            entryKey("enter", e, modifiers: 0)
            if action == 6 { focus(nil) }
        case 5, 107: tab(back: false, fieldsOnly: true)
        case 7, 108: tab(back: true, fieldsOnly: true)
        case 109: focus(nil)
        default:
            guard let key = Self.imeKeys[action] else { return false }
            entryKey(key, e, modifiers: 0)
        }
        onFieldSync?(painter.field, false)
        return true
    }

    func fieldIsVisible(_ e: Element?, forTab: Bool = false) -> Bool {
        guard let e else { return false }
        return LoomFocusTraversal.isVisible(e, in: runtime, forTab: forTab)
    }

    private func forEachVisibleField(forTab: Bool = false, pickers: Bool = false, _ body: (Element) -> Void) {
        func visit(_ e: Element) {
            if Field.takes(e) || (forTab || pickers) && e.kind == .timePicker, fieldIsVisible(e, forTab: forTab) { body(e) }
        }
        visit(runtime.root)
        runtime.root.forEachDescendant(visit)
    }

    private static let tabKinds = Field.kinds.union([.timePicker])

    private var fieldCount: Int {
        var count = 0
        forEachVisibleField(forTab: true) { if !$0.style.disabled { count += 1 } }
        return count
    }

    var hasMultipleFields: Bool {
        if fieldCount > 1 { return true }
        session.realizeAllRows(containing: Self.tabKinds)
        return fieldCount > 1
    }

    private func spot(_ e: Element, _ field: Field, _ p: CGPoint) -> FieldSpot {
        window(e).inverse.map { FieldLayout(e, type, field: field, texts: painter.texts).spot($0.apply(p)) } ?? FieldSpot(offset: 0, line: 0)
    }

    private func character(_ e: Element, _ field: Field, under p: CGPoint) -> Int {
        window(e).inverse.map { FieldLayout(e, type, field: field, texts: painter.texts).character(under: $0.apply(p)) } ?? 0
    }

    private func clears(_ e: Element, at local: CGPoint) -> Bool {
        let field = painter.field.flatMap { $0.element === e ? $0 : nil }
        return e.kind == .searchField && FieldLayout(e, type, field: field, texts: painter.texts).search?.cancels(at: local, scale: painter.scale) == true
    }

    private func cancelSearch(_ e: Element) {
        guard let field = painter.field, field.element === e else {
            let field = Field(e, texts: painter.texts, session: 0, since: clock.now)
            if field.edit.text.isEmpty, painter.texts.search(e) != nil {
                painter.texts.forgetSearch(e)
                return reportFocus(e, focused: false, responder: false)
            }
            field.edit = LoomTextEdit()
            save(field)
            if painter.texts.search(e) != nil { painter.texts.keepSearch(field, in: runtime) }
            return
        }
        if field.edit.text.isEmpty { focus(nil) } else { clear(field) }
    }

    private func clear(_ field: Field) { edited(field) { $0.replace(0..<$0.length, with: "") } }

    private func escape(_ field: Field) {
        if field.element?.kind == .searchField { clear(field) }
        focus(nil)
    }

    private func refuses(_ text: String, in field: Field) -> Bool {
        let edit = field.edit, selection = NSRange(location: edit.selection.lowerBound, length: edit.selection.count)
        return field.element?.kind == .searchField && !LoomSearchFieldReplacement(text, range: selection, fieldIsEmpty: edit.text.isEmpty).isAccepted
    }

    func replace(_ range: Range<Int>, with text: String, in field: Field) { edited(field) { $0.replace(range, with: text) } }

    private func edited(_ field: Field, pasting: Bool = false, _ change: (inout LoomTextEdit) -> Void) {
        var edit = field.edit
        change(&edit)
        guard !pasting || edit != field.edit else { return loom_host_redraw() }
        field.token = nil
        field.edit = edit
        save(field)
        refresh(field)
        tellHost(field)
    }

    private func tellHost(_ field: Field) {
        if painter.field === field, field.editor.batchDepth == 0 { onFieldSync?(field, false) }
    }

    private func refresh(_ field: Field) {
        field.since = clock.now
        reveal(field)
        publish()
        loom_host_redraw()
    }

    private func save(_ field: Field) {
        let before = field.synced
        guard field.ownsInput, let e = field.element, let text = field.unsaved() else { return }
        if e.kind == .codeField || !e.style.secretField.isEmpty {
            keep(e, text, kind: text.count < before.count ? "delete" : "type")
            if e.kind == .codeField, text.count >= max(before.count, Field.limit(e)) { submit(e, text) }
            return
        }
        if let key = FieldTexts.key(e) {
            painter.texts[key] = text
            typed?(key.name, text, field.edit.caret)
            return
        }
        if let slot = e.style.binding {
            runtime.set(slot: Int(slot), .string(text))
            (e.textLayout as? TokenList)?.typed = text
        }
        if let action = e.style.onChange {
            runtime.perform(action: action, on: e, arguments: [.string(text)], directInput: true)
            takeBoundText(field)
        }
    }

    private func takeBoundText(_ field: Field) {
        guard let e = field.element, FieldTexts.key(e) == nil, let slot = e.style.binding, field.edit.marked == nil, field.editor.batchDepth == 0 else { return }
        _ = field.sync(text: runtime.slots[Int(slot)].text)
    }

    private func keep(_ e: Element, _ text: String, kind: String) {
        if let key = FieldTexts.key(e) { painter.texts[key] = text }
        if let slot = e.style.binding { runtime.set(slot: Int(slot), .string(text)) }
        if let action = e.style.onChange {
            let change: Value = e.style.secretField.isEmpty ? .record(["code": .string(text), "kind": .string(kind)]) : LoomSecretEdit.report(text, kind: .string(kind))
            runtime.perform(action: action, on: e, arguments: [change])
        }
    }

    func submit(_ e: Element, _ text: String) {
        guard !e.style.disabled, !isBusy(e) else { return }
        let text = FieldTexts.value(text, for: e)
        guard e.kind != .codeField || text.count == Field.limit(e) else { return shakeEmptyCell(e) }
        if !e.style.secretField.isEmpty {
            #if os(Linux) || os(Windows)
            secretInputs[e.style.secretField]?.field.onSubmit?(text)
            #endif
            submitted?(e.style.secretField, text)
        }
        if let action = e.style.onTap { runtime.perform(action: action, on: e, arguments: e.style.secretField.isEmpty ? [.string(text)] : [], directInput: true) }
    }

    func shakeEmptyCell(_ e: Element) {
        guard !e.style.disabled, let cell = painter.digits(e).entry.firstEmpty, focus(e, selectAll: false), let field = painter.field, field.element === e else { return }
        change(e, field) { $0.focused = cell }
        refresh(field)
        tellHost(field)
        painter.shakes.begin(e, cell: cell, at: clock.now)
    }

    private func refuse(_ e: Element) {
        painter.shakes.begin(e, cell: painter.digits(e).entry.focused, at: clock.now)
        Self.beep()
        loom_host_redraw()
    }

    private func removes(_ e: Element, before edit: LoomTextEdit) -> Bool {
        guard let action = e.style.onRemove, edit.selection == 0..<0,
              e.kind == .textField ? edit.length == 0 : e.kind == .tokenField && e.style.stepCount == 0 else { return false }
        runtime.perform(action: action, on: e, arguments: [.null])
        return true
    }

    func input(_ key: String, secretOnly: Bool = false) -> Element? {
        var secret: Element?, ordinary: Element?
        forEachVisibleField {
            if secret == nil, $0.style.secretField == key { secret = $0 }
            if ordinary == nil, $0.style.id == key { ordinary = $0 }
        }
        return secret ?? (secretOnly ? nil : ordinary)
    }

    func holds(_ key: String) -> Bool { input(key) != nil }

    private func textKey(_ name: String) -> FieldTexts.Key? {
        #if os(Linux) || os(Windows)
        if secretInputs[name] != nil { return .secret(name) }
        #endif
        guard shown, let e = input(name) else { return nil }
        return e.style.secretField == name ? .secret(name) : .id(name)
    }

    func text(_ key: String) -> String {
        pendingFieldText[key] ?? textKey(key).map { painter.texts[$0] } ?? ""
    }

    func setText(_ key: String, _ text: String, caret: Int? = nil) {
        guard let target = textKey(key) else {
            pendingFieldText[key] = text
            return
        }
        pendingFieldText[key] = nil
        setText(target, text, caret: caret)
    }

    func setText(_ key: FieldTexts.Key, _ text: String, caret: Int? = nil) {
        if case let .secret(name) = key, shown, let e = input(name, secretOnly: true) {
            painter.texts[key] = FieldTexts.value(text, for: e)
        } else {
            painter.texts[key] = text
        }
        loom_host_redraw()
        guard let field = painter.field, let e = field.element, FieldTexts.key(e) == key else { return }
        _ = field.sync()
        if let caret { field.edit.place(min(max(0, caret), field.edit.length)) }
        refresh(field)
    }

    func submit(_ key: String) {
        if let e = input(key) { submit(e, painter.texts.text(e)) }
    }

    @discardableResult
    func focus(on key: String, selectAll: Bool = false) -> Bool {
        guard let e = input(key), !e.style.disabled else { return false }
        return focus(e, selectAll: selectAll)
    }

    func blurAll() {
        var top = self
        while let next = top.parent { top = next }
        top.blur()
    }

    func focus(_ e: Element, selectAll: Bool) -> Bool {
        if painter.field?.element !== e {
            blurAll()
            focus(e)
        }
        if selectAll, let field = painter.field, field.element === e, !Field.takesKeys(e) { selectAllText(in: field) }
        return true
    }

    func draw(_ art: @escaping (String, Canvas, CGRect) -> Bool) { painter.art = { art($0, $1.unturned, $2) } }

    private func settle(_ field: Field) {
        if field.edit.marked != nil { edited(field) { $0.unmark() } }
    }

    private func selectAllText(in field: Field) {
        settle(field)
        edited(field) { $0.select(0..<$0.length) }
    }

    private static func accepted(_ text: String, to field: Field) -> String {
        field.element?.kind == .codeField ? LoomCodeEntry.digits(in: text).map(String.init).joined() : text
    }

    private func token(_ e: Element, at local: CGPoint) -> TokenList.Hit? {
        e.kind == .tokenField && !e.style.disabled ? type.tokens(e).hit(local, in: e) : nil
    }

    private func token(_ node: Access.Node) -> UInt32? {
        node.element.kind == .tokenField ? type.tokens(node.element).tokens.first { $0.part == node.part && $0.title == node.label }?.part : nil
    }

    private func choose(_ token: UInt32, of e: Element) {
        focus(e)
        guard let field = painter.field, field.element === e else { return }
        settle(field)
        select(token, in: field)
    }

    private func select(_ token: UInt32?, in field: Field) {
        field.edit.place(token == nil ? field.edit.length : 0)
        field.token = token
        refresh(field)
        tellHost(field)
    }

    private func remove(_ token: TokenList.Token, from e: Element) {
        type.tokens(e).removed.insert(token.part)
        if let action = e.style.onRemove { runtime.perform(action: action, on: e, arguments: [.int(token.id)], directInput: true) }
    }

    private func stepTokens(_ field: Field, _ e: Element, _ key: String) -> Bool {
        guard e.kind == .tokenField, !isBusy(e), field.edit.marked == nil, field.edit.selection.isEmpty, field.edit.caret == 0,
              let step = type.tokens(e).step(key, from: field.token, typed: !field.edit.text.isEmpty) else { return false }
        switch step {
        case let .select(token): select(token, in: field)
        case let .remove(token, next: next):
            select(next, in: field)
            remove(token, from: e)
        }
        return true
    }

    private func clearQueries() -> Bool {
        let grown = type.grown
        guard !grown.isEmpty else { return false }
        type.grown = []
        var changed = false
        for (e, untouched, end) in grown where fieldIsVisible(e) {
            e.scrollOffset.y = end
            let active = painter.field.flatMap { $0.element === e ? $0 : nil }
            let field = active ?? Field(e, texts: painter.texts, session: 0, since: clock.now)
            _ = active?.sync()
            let newer = e.style.binding.map { runtime.slots[Int($0)].text != e.style.text } ?? false
            if untouched, !newer, !field.edit.text.isEmpty {
                _ = field.editor.reset(text: "")
                save(field)
                changed = true
            }
            guard let active else { continue }
            active.token = nil
            refresh(active)
            tellHost(active)
        }
        return changed
    }

    private func finishImeEdit(_ field: Field, _ result: LoomFieldEditResult) -> Bool {
        guard !result.rejected else { return false }
        if let e = field.element, e.kind == .codeField, e.style.disabled || isBusy(e), let entry = painter.look(e).digits?.entry {
            _ = field.editor.reset(text: entry.code)
            field.edit.place(entry.caret)
        } else if result.committed {
            save(field)
        }
        refresh(field)
        tellHost(field)
        return true
    }

    func imeBatch(begin: Bool, session: UInt64) -> Bool {
        guard let field = painter.field, field.element != nil, field.editor.sessionID == session else { return false }
        if begin {
            return field.editor.beginBatchEdit(session: session)
        }
        return finishImeEdit(field, field.editor.endBatchEdit(session: session))
    }

    func imeSetComposingText(_ text: String, cursor: Int, session: UInt64) -> Bool {
        if imeEntry(session) != nil {
            composed = (text, session)
            onFieldSync?(painter.field, false)
            return true
        }
        guard let field = painter.field, field.element != nil, field.editor.sessionID == session else { return false }
        return finishImeEdit(field, field.editor.setComposingText(Self.accepted(text, to: field), newCursorPosition: cursor, session: session))
    }

    func imeCommitText(_ text: String, cursor: Int, session: UInt64) -> Bool {
        if let e = imeEntry(session) { return imeEnter(e, text.isEmpty ? [] : [KeyEntry.text("insert", text)]) }
        guard let field = painter.field, let e = field.element, field.editor.sessionID == session else { return false }
        if takesCodeKeys(e, field), !text.isEmpty {
            typeCode(text, into: field, element: e)
            return true
        }
        return finishImeEdit(field, field.editor.commitText(Self.accepted(text, to: field), newCursorPosition: cursor, session: session))
    }

    func imeSetComposingRegion(start: Int, end: Int, session: UInt64) -> Bool {
        guard imeEntry(session) == nil else { return false }
        guard let field = painter.field, field.element != nil, field.editor.sessionID == session else { return false }
        return finishImeEdit(field, field.editor.setComposingRegion(utf16Start: start, utf16End: end, session: session))
    }

    func imeFinishComposingText(session: UInt64) -> Bool {
        if let e = imeEntry(session) {
            let text = composed?.session == session ? composed?.text ?? "" : ""
            return imeEnter(e, text.isEmpty ? [] : [KeyEntry.text("insert", text)])
        }
        guard let field = painter.field, field.element != nil, field.editor.sessionID == session else { return false }
        return finishImeEdit(field, field.editor.finishComposingText(session: session))
    }

    func imeSetSelection(start: Int, end: Int, session: UInt64) -> Bool {
        guard let field = painter.field, field.element != nil, field.editor.sessionID == session else { return false }
        return finishImeEdit(field, field.editor.setSelection(utf16Start: start, utf16End: end, session: session))
    }

    func imeReplaceText(start: Int, end: Int, text: String, cursor: Int, session: UInt64) -> Bool {
        if let e = imeEntry(session) { return imeEnter(e, text.isEmpty ? [] : [KeyEntry.text("insert", text)]) }
        guard let field = painter.field, field.element != nil, field.editor.sessionID == session else { return false }
        return finishImeEdit(field, field.editor.replaceText(utf16Start: start, utf16End: end, text: Self.accepted(text, to: field), newCursorPosition: cursor, session: session))
    }

    func imeDeleteSurrounding(before: Int, after: Int, codePoints: Bool, session: UInt64) -> Bool {
        if let e = imeEntry(session) { return imeEnter(e, (before > 0 ? [KeyEntry.command("deleteBackward")] : []) + (after > 0 ? [KeyEntry.command("deleteForward")] : [])) }
        guard let field = painter.field, let e = field.element, field.editor.sessionID == session else { return false }
        if before == 1, after == 0, takesCodeKeys(e, field) {
            codeKey("backspace", e, field)
            return true
        }
        if before == 1, after == 0, stepTokens(field, e, "backspace") { return true }
        let result = codePoints
            ? field.editor.deleteSurroundingTextInCodePoints(beforeCodePoints: before, afterCodePoints: after, session: session)
            : field.editor.deleteSurroundingText(beforeUTF16: before, afterUTF16: after, session: session)
        return finishImeEdit(field, result)
    }

    func imePerformAction(_ action: UInt32, session: UInt64) -> Bool {
        if let e = imeEntry(session) { return imeAct(action, e) }
        guard let field = painter.field, let e = field.element, field.editor.sessionID == session else { return false }
        if takesCodeKeys(e, field), let key = Self.imeKeys[action] {
            codeKey(key, e, field, modifiers: action == 108 ? 1 : 0)
            return true
        }
        let edit = field.edit, selection = edit.selection
        func move(_ offset: Int) -> Bool {
            field.token = nil
            field.edit.place(offset)
            return finishImeEdit(field, LoomFieldEditResult(selectionChanged: true))
        }
        func erase(_ before: Int, _ after: Int) -> Bool {
            finishImeEdit(field, selection.isEmpty ? field.editor.deleteSurroundingText(beforeUTF16: before, afterUTF16: after, keepingComposition: false, session: session)
                : field.editor.commitText("", newCursorPosition: 1, session: session))
        }
        switch action {
        case 2, 3, 4, 6, 100:
            let committed = field.editor.finishComposingText(session: session).committed
            let entered = committed && e.kind == .codeField && field.edit.text != field.synced && painter.digits(e).entry.isComplete
            if committed { save(field) }
            if e.kind == .codeField || !e.style.secretField.isEmpty {
                if !entered { submit(e, field.edit.text) }
            } else if let tap = e.style.onTap {
                if !isBusy(e) { runtime.perform(action: tap, on: e, arguments: [.string(field.edit.text)], directInput: true) }
                takeBoundText(field)
            } else if action == 100, Field.takesLines(e) {
                return finishImeEdit(field, field.editor.commitText("\n", newCursorPosition: 1, session: session))
            }
            if action == 6 { focus(nil) } else { return finishImeEdit(field, LoomFieldEditResult()) }
        case 5, 107: tab(back: false, fieldsOnly: true)
        case 7, 108: tab(back: true, fieldsOnly: true)
        case 101:
            guard stepTokens(field, e, "backspace") || removes(e, before: edit) else { return erase(1, 0) }
            takeBoundText(field)
            return finishImeEdit(field, LoomFieldEditResult())
        case 102: return erase(0, 1)
        case 103: return stepTokens(field, e, "left") || move(selection.isEmpty ? edit.before(edit.caret) : selection.lowerBound)
        case 104: return stepTokens(field, e, "right") || move(selection.isEmpty ? edit.after(edit.caret) : selection.upperBound)
        case 105: return move(0)
        case 106: return move(edit.length)
        case 109: escape(field)
        default: return false
        }
        return true
    }

    func imeDismissed(session: UInt64) {
        guard let field = painter.field, field.editor.sessionID == session else { return }
        focus(nil)
    }

    private func reveal(_ field: Field, always: Bool = true) {
        guard let e = field.element, e.kind != .codeField else { return }
        if always, e.kind == .tokenField { type.tokens(e).reveal(field.token, in: e) }
        let layout = FieldLayout(e, type, field: field, texts: painter.texts)
        guard always || layout.sizes != field.revealed else { return }
        field.revealed = layout.sizes
        if Field.multiline(e) {
            let caret = layout.caret(field.edit.caret), kept = min(field.scroll, layout.overflow)
            let above = Double(caret.minY) - Field.margin, below = Double(caret.maxY - layout.area.height) + Field.margin
            field.scroll = max(0, min(layout.overflow, kept + (above < 0 ? above : max(0, below))))
            return
        }
        let width = Double(layout.area.width), reach = layout.reach(field.edit.caret)
        field.shift = max(0, min(max(0, layout.textWidth + 2 - width), reach.lowerBound < field.shift ? reach.lowerBound : max(field.shift, reach.upperBound + 2 - width)))
    }

    private func publish() {
        if parent == nil, painter.field == nil, painter.timeEntry == nil, Desktop.stage?.publishText(on: self) == true { return }
        if let entry = painter.timeEntry { return loom_host_field(entry.session, "", true, 0, 0, .max, .max, 0, 0, 0, 0) }
        if painter.field == nil, parent != nil || nested.values.contains(where: \.editing) { return }
        let e = painter.field?.element, edit = painter.field?.edit, secure = painter.field?.ownsInput == false || (e.map { Field.secret($0) || Field.takesKeys($0) } ?? false)
        let marked = edit?.marked, none = UInt32.max
        let caret = painter.field.flatMap { self.caret($0.session, $0.edit.selection) } ?? CGRect.zero
        loom_host_field(painter.field?.session ?? 0, secure ? "" : edit?.text ?? "", secure, UInt32(edit?.anchor ?? 0), UInt32(edit?.caret ?? 0),
                        marked.map { UInt32($0.lowerBound) } ?? none, marked.map { UInt32($0.upperBound) } ?? none,
                        Float(caret.minX), Float(caret.minY), Float(caret.width), Float(caret.height))
        guard let field = painter.field, let edit else { return }
        guard Log.verbose else { return }
        let line = "field \(field.session) \(secure ? "secure" : edit.text.debugDescription) selection \(edit.anchor)..\(edit.caret) marked \(marked.map { "\($0.lowerBound)..\($0.upperBound)" } ?? "none") undo \(edit.undoDepth) caret \(caret.minX) \(caret.minY) \(caret.width) \(caret.height)"
        if line != traced { Log.warn(line) }
        traced = line
    }

    private func owner(_ session: UInt32) -> Screen? {
        painter.field?.session == session || painter.timeEntry?.session == session ? self : nested.values.lazy.compactMap { $0.owner(session) }.first
    }

    func edit(_ sent: UInt32, session: UInt32, range: Range<Int>?, text: String, selected: Range<Int>?) {
        let isRepeat = sent == Self.repeatedText, kind = isRepeat ? 0 : sent
        if painter.hostMenu != nil, [0, 1, 4].contains(kind), (owner(session) ?? self).painter.field?.edit.marked == nil {
            if kind == 0, !text.isEmpty {
                painter.hostMenu?.type(text)
                loom_host_redraw()
            }
            return
        }
        if let owner = owner(session), owner !== self { return owner.edit(kind, session: session, range: range, text: text, selected: selected) }
        if kind == 0, painter.timeEntry?.session == session { return type(text) }
        if kind == 0, text.count == 1, typeIntoGame(text.lowercased(), isRepeat: isRepeat) { return loom_host_redraw() }
        guard let field = painter.field, field.session == session, let e = field.element else { return }
        guard !Field.secret(e) && e.kind != .codeField || kind == 0 || kind == 4 else { return }
        tooltips.dismiss()
        if kind == 0, painter.menu != nil {
            painter.menu?.type(text, at: clock.now)
            return loom_host_redraw()
        }
        painter.menu = nil
        if kind == 4, let taken = documentTakes(text, pastedInto: e) { guard !taken, settleField(field) else { return } }
        if KeyEntry.holds(e) {
            if kind == 4 || kind == 0 && !text.isEmpty { enter(e, KeyEntry.text(kind == 4 ? "paste" : "insert", text)) }
            return
        }
        if kind == 4, e.kind == .codeField { return pasteCode(text, into: field, element: e) }
        takeBoundText(field)
        if e.kind == .codeField { return text.isEmpty ? () : typeCode(text, into: field, element: e) }
        edited(field, pasting: kind == 4) { edit in
            switch kind {
            case 0, 4:
                if text.isEmpty, range == nil { edit.cancel() } else if !refuses(text, in: field) {
                    let insert = e.kind == .searchField ? LoomSingleLine.flattened(text) : text
                    edit.replace(range, with: kind == 4 ? edit.pasted(insert) : insert, as: kind == 0 ? .typing : .other)
                }
            case 1: edit.mark(range, with: text, selected: selected)
            case 2: edit.unmark()
            default: if let range { edit.select(range) }
            }
        }
    }

    private func typeIntoGame(_ letter: String, isRepeat: Bool) -> Bool {
        guard painter.field == nil, !keepsShortcuts else { return false }
        if let child = keyboardChild, child.typeIntoGame(letter, isRepeat: isRepeat) { return true }
        return playKey(letter, modifiers: isRepeat ? 32 : 0) != nil
    }

    func caret(_ session: UInt32, _ range: Range<Int>) -> CGRect? {
        if let owner = owner(session), owner !== self { return owner.caret(session, range) }
        guard let field = painter.field, field.session == session, let e = field.element else { return nil }
        if KeyEntry.holds(e) { return window(e).then(placement).bounds(CGRect(origin: .zero, size: e.frame.size)) }
        if e.kind == .codeField {
            let entry = painter.digits(e).entry
            return window(e).then(placement).bounds(LoomCodeCells(count: entry.digits.count, in: e.frame.size).frame(entry.cell(at: range.lowerBound)))
        }
        let layout = FieldLayout(e, type, field: field, texts: painter.texts), area = layout.area
        var rect = layout.caret(range.lowerBound)
        if !range.isEmpty, let first = layout.rects(range).first { rect = first }
        let left = min(max(rect.minX, area.minX), area.maxX), top = min(max(rect.minY, area.minY), area.maxY)
        return window(e).then(placement).bounds(CGRect(x: left, y: top, width: max(0, min(rect.maxX, area.maxX) - left), height: max(0, min(rect.maxY, area.maxY) - top)))
    }

    func index(_ session: UInt32, _ p: CGPoint) -> Int? {
        if let owner = owner(session), owner !== self { return owner.index(session, owner.placement.inverse?.apply(p) ?? p) }
        guard let field = painter.field, field.session == session, let e = field.element, !KeyEntry.holds(e), e.kind != .codeField else { return nil }
        return spot(e, field, p).offset
    }

    func paste(_ text: String) {
        if painter.hostMenu != nil { return }
        if painter.field == nil, let child = nested.values.first(where: \.editing) { return child.paste(text) }
        if let field = painter.field, let e = field.element, let taken = documentTakes(text, pastedInto: e) { guard !taken, settleField(field) else { return } }
        type(text)
    }

    func type(_ text: String) {
        if painter.hostMenu != nil { return }
        hideTooltips()
        if let entry = painter.timeEntry, let e = entry.element {
            if !isBusy(e), let time = entry.type(text) { change(e, time) }
            return
        }
        if painter.field == nil, let child = nested.values.first(where: \.editing) { return child.type(text) }
        guard let field = painter.field else { return }
        takeBoundText(field)
        guard !refuses(text, in: field) else { return }
        if let e = field.element, KeyEntry.holds(e) { return enter(e, KeyEntry.text("paste", text)) }
        if let e = field.element, e.kind == .codeField { return pasteCode(text, into: field, element: e) }
        let insert = field.element?.kind == .searchField ? LoomSingleLine.flattened(text) : text
        edited(field, pasting: true) { $0.replace(with: $0.pasted(insert)) }
    }

    static func codeCell(of e: Element, at local: CGPoint) -> Int? { LoomCodeCells(count: Field.limit(e), in: e.frame.size).index(at: local) }

    private func change(_ e: Element, _ field: Field, _ body: (inout LoomCodeEntry) -> Void) {
        let digits = painter.digits(e)
        body(&digits.entry)
        _ = field.editor.reset(text: digits.entry.code)
        field.edit.place(digits.entry.caret)
    }

    private func pickCell(_ e: Element, _ field: Field, at p: CGPoint) {
        guard let cell = window(e).inverse.flatMap({ Self.codeCell(of: e, at: $0.apply(p)) }) else { return }
        change(e, field) { $0.focused = cell }
    }

    private func focus(_ e: Element, cell: Int) {
        focus(e)
        guard let field = painter.field, field.element === e, cell < Field.limit(e) else { return }
        settle(field)
        change(e, field) { $0.focused = cell }
        refresh(field)
        tellHost(field)
    }

    private func report(_ e: Element, _ field: Field, kind: String) {
        _ = field.unsaved()
        keep(e, field.edit.text, kind: kind)
    }

    private func pasteCode(_ text: String, into field: Field, element e: Element) {
        guard !e.style.disabled, !isBusy(e), let digits = LoomCodeEntry.pasted([text]), digits.count == Field.limit(e) else { return }
        change(e, field) {
            for (cell, digit) in digits.enumerated() { _ = $0.set(digit, at: cell) }
            $0.focused = digits.count - 1
        }
        report(e, field, kind: "paste")
        submit(e, field.edit.text)
        refresh(field)
        tellHost(field)
    }

    private func typeCode(_ text: String, into field: Field, element e: Element) {
        guard !e.style.disabled, !isBusy(e) else { return }
        let digits = LoomCodeEntry.digits(in: text)
        if digits.isEmpty { refuse(e) }
        for digit in digits where painter.field === field {
            var submits = false
            change(e, field) {
                guard let cell = $0.focused else { return }
                _ = $0.set(digit, at: cell)
                let next = $0.advance(from: cell)
                ($0.focused, submits) = (next.focus ?? cell, next.submits)
            }
            report(e, field, kind: "type")
            if submits {
                submit(e, field.edit.text)
                break
            }
        }
        refresh(field)
        tellHost(field)
    }

    private func takesCodeKeys(_ e: Element, _ field: Field) -> Bool { e.kind == .codeField && field.edit.marked == nil }

    private func codeKey(_ name: String, _ e: Element, _ field: Field, modifiers: UInt32 = 0) {
        switch LoomCodeFieldKey(Self.documented[name] ?? name, modifiers: Self.flags(modifiers), locked: e.style.disabled, busy: isBusy(e)) {
        case .delete:
            var deletes = false
            change(e, field) {
                guard let cell = $0.focused else { return }
                deletes = $0.set(nil, at: cell)
                $0.focused = max(0, cell - 1)
            }
            if deletes { report(e, field, kind: "delete") }
        case let .move(right):
            var submits = false
            change(e, field) {
                guard let next = $0.move(right: right) else { return }
                ($0.focused, submits) = (next.focus, next.submits)
            }
            if submits { submit(e, field.edit.text) }
        case .submit: submit(e, field.edit.text)
        case .refuse: refuse(e)
        case let .leave(forward): return tab(back: !forward)
        case .pass where name == "tab": return tab(back: modifiers & 1 != 0)
        case .digit, .ignore, .pass: return
        }
        refresh(field)
        tellHost(field)
    }

    static var beep: () -> Void = {}
    static var copy: (String) -> Bool = { text in
        loom_host_copy(text)
        return true
    }

    #if os(Linux)
    static var offerSelection: ((String) -> Void)? = { loom_host_select($0) }
    static var pasteSelection: (() -> Void)? = { loom_host_paste_selection() }
    #else
    static var offerSelection: ((String) -> Void)?
    static var pasteSelection: (() -> Void)?
    #endif

    private static func copyVisible(_ text: String) -> Bool {
        Log.note("copied \(text.debugDescription)")
        return copy(text)
    }

    static let editKeys = ["enter", "backspace", "delete", "left", "right", "up", "down", "home", "end", "tab", "escape", "pageup", "pagedown", "a", "c", "x", "z", "space"]
    static let keys = editKeys + "bdefghijklmnopqrstuwy0123456789".map(String.init) + ["menu"]
    static let documented = ["enter": "return", "backspace": "delete", "delete": "forwardDelete", "left": "left", "right": "right", "up": "up", "down": "down",
                                     "home": "home", "end": "end", "escape": "escape", "pageup": "pageUp", "pagedown": "pageDown", "space": "space"]

    var openMenu: EditMenu? { painter.menu }
    var closingMenu: EditMenu? { painter.closingMenu }
    var enclosing: Screen? { parent }
    var viewport: CGSize { size }
    var nestedScreens: [Screen] { Array(nested.values) }
    var holdsKeyboard: Bool { painter.field?.element != nil || painter.timeEntry?.element != nil || focused != nil || nested.values.contains(where: \.holdsKeyboard) }

    func unfocus() {
        wantedFocus = nil
        focus(nil)
    }

    var editing: Bool { painter.field?.element != nil || painter.timeEntry?.element != nil || nested.values.contains(where: \.editing) }

    func show(_ values: [String: Value]) {
        updates.merge(values) { $1 }
        loom_host_redraw()
    }

    @discardableResult
    func send(_ name: String, _ arguments: [Value] = []) -> Bool { runtime.handle(name, arguments) }

    func meta(_ key: String) -> Value? { openingMeta[key] ?? document.meta[key] }

    var playsFixture: Bool { fixture != nil || painter.isFixture }

    func localized(_ key: String) -> String { environment.localized(key) }

    var unmetNeeds: [String] {
        LoomScreenHeader(id: title, meta: document.meta).requires.filter { !LoomScreenHeader(id: title, requires: [$0]).isSatisfied(hasAccount: true, state: state) }
    }

    func text(_ spans: [Span], width: Double = .infinity) -> TextBlock { type.block(Typesetter.Key(spans: spans, width: width)) }

    func ink(_ name: String) -> Ink { type.palette.ink(.token(name), "text") }

    func face(_ spec: FontSpec) -> Face { type.palette.face(spec) }

    func passEvent() { passed = true }

    private func handles(_ name: String) -> Bool { (routesKeys || name != "key") && document.handlers.contains { $0.name == name } }

    func offers(_ name: String, _ arguments: [Value]) -> Bool {
        let outer = passed
        defer { passed = outer }
        passed = false
        return runtime.handle(name, arguments) && !passed
    }

    private func documentID(_ e: Element, _ handler: String) -> String? {
        handles(handler) && ([.textField, .searchField].contains(e.kind) || handler == "fieldKey" && KeyEntry.holds(e)) ? LoomFocusTraversal.fieldId(e) : nil
    }

    private func offersKey(_ name: String, in field: Element?, send: Bool = false, modifiers: UInt32) -> Bool {
        if let id = field.flatMap({ documentID($0, "fieldKey") }),
           offers("fieldKey", [.string(name), .string(id), .bool(send), Self.modifiers(modifiers)]) { return true }
        return handles("key") && offers("key", [.string(name), Self.modifiers(modifiers), .bool(modifiers & 32 != 0)])
    }

    private func documentTakes(_ name: String, typedInto e: Element, modifiers: UInt32) -> Bool? {
        guard name != "space", let key = name == "tab" ? name : Self.documented[name], documentID(e, "fieldKey") != nil else { return nil }
        return offersKey(key, in: e, send: name == "enter" && (modifiers & 5 == 0 || modifiers & 16 != 0), modifiers: modifiers)
    }

    private var keyboardChild: Screen? {
        guard painter.field == nil, painter.timeEntry == nil, focused == nil else { return nil }
        return keyScreen?() ?? nested.values.first(where: \.holdsKeyboard) ?? hoveredChild
    }

    var keepsShortcuts: Bool {
        painter.menu != nil || painter.hostMenu != nil || painter.field?.edit.marked != nil || nested.values.contains(where: \.keepsShortcuts)
    }

    func takesShortcut(_ name: String, modifiers: UInt32) -> Bool {
        if let menu = painter.hostMenu, name.count == 1 {
            if modifiers & 16 != 0, modifiers & 5 == 0 { menu.press(LoomMenuKeyPress(command: name)) }
            loom_host_redraw()
            return true
        }
        guard routesShortcutKeys, modifiers & 30 == 18, LoomKeyNames.shortcut(0, characters: name, modifiers: .control) != nil, !keepsShortcuts else { return false }
        if editing ? ["a", "c", "x", "z"].contains(name) : name == "c" && copyingScreen != nil { return false }
        if let child = keyboardChild, child.takesShortcut(name, modifiers: modifiers) { return true }
        var names = [name]
        if modifiers & 1 == 0 {
            if name == "f" { names = ["search", name] }
            if "rt0123456789".contains(name) { names = ["cmd" + name.uppercased(), name] }
        }
        guard names.contains(where: { offersKey($0, in: painter.field?.element, modifiers: modifiers) }) else { return false }
        hideTooltips()
        loom_host_redraw()
        return true
    }

    private func documentTakes(_ text: String, pastedInto e: Element) -> Bool? {
        documentID(e, "paste").map { offers("paste", [.string($0), .string(e.style.secretField.isEmpty ? text : "")]) }
    }

    private func settleField(_ original: Field) -> Bool {
        let changed = runtime.hasPendingChanges
        if changed {
            keepElements()
            _ = layout(in: size)
        }
        guard let field = painter.field, field.element.map(Field.opens) == true, fieldIsVisible(field.element) else { return false }
        if changed, field.sync() {
            refresh(field)
            tellHost(field)
        }
        return painter.field === original
    }

    func wantFocus(_ id: String, selectAll: Bool) {
        leaving = nil
        if runtime.hasPendingChanges || !focusField(id, selectAll: selectAll) { wantedFocus = (id, selectAll) }
        loom_host_redraw()
    }

    func endEditing() {
        wantedFocus = nil
        leaving = painter.field
        loom_host_redraw()
    }

    private func focusField(_ id: String, selectAll: Bool) -> Bool {
        var found: Element?
        forEachVisibleField(pickers: true) { e in
            if found == nil, !e.style.disabled, Self.chain(e).contains(where: { $0.style.id == id }) { found = e }
        }
        guard let found, hasKeyboard() else { return false }
        unrevealed = found
        if found.kind == .timePicker {
            if painter.timeEntry?.element !== found { blurAll() }
            focus(found, field: 0)
            return true
        }
        if selectAll, painter.field?.element === found { _ = painter.field?.sync() }
        return focus(found, selectAll: selectAll)
    }

    func takes(_ name: String, modifiers: UInt32) -> Bool {
        if painter.hostMenu != nil || nestedScreens.contains(where: \.showsMenu) {
            key(name, modifiers: modifiers)
            return true
        }
        if name == "escape", cancelTextDrag() || cancelReorder() || cancelToggle() { return true }
        if name == "escape", painter.menu == nil, closeSwipes() { return true }
        if painter.menu != nil {
            key(name, modifiers: modifiers)
            return true
        }
        if operate(name) { return true }
        if let child = keyboardChild, child.takes(name, modifiers: modifiers) { return true }
        guard let name = name == "tab" && document.functions.contains("ui.pass") ? name : Self.documented[name] else { return false }
        hideTooltips()
        loom_host_redraw()
        passed = false
        if let taken = playKey(name, modifiers: modifiers) { return taken }
        return routesKeys && runtime.handle("key", [.string(name), Self.modifiers(modifiers), .bool(modifiers & 32 != 0)]) && !passed
    }

    func key(_ name: String, modifiers: UInt32) {
        hideTooltips()
        if let menu = painter.hostMenu {
            if name == "space" { menu.type(" ") } else { menu.press(LoomMenuKeyPress(key: Self.documented[name], modifiers: Self.flags(modifiers), isRepeat: modifiers & 32 != 0)) }
            return loom_host_redraw()
        }
        if let child = nestedScreens.first(where: \.showsMenu) { return child.key(name, modifiers: modifiers) }
        if name == "escape", cancelTextDrag() || cancelReorder() || cancelToggle() { return }
        let extending = modifiers & 1 != 0, command = modifiers & 16 != 0, word = modifiers & 4 != 0 || (modifiers & 2 != 0 && modifiers & 16 != 0)
        loom_host_redraw()
        if let action = painter.menu?.press(Self.documented[name]) {
            switch action {
            case let .activate(row): if let chosen = painter.menu?.rows[row].command { choose(chosen) }
            case .close: painter.menu = nil
            default: break
            }
            return
        }
        if name == "c", !editing, let screen = copyingScreen { return screen.copy(screen.painter.selection?.selected ?? "", ofSelection: true) }
        if name == "escape", painter.field?.edit.marked == nil, closeSwipes() { return }
        if let entry = painter.timeEntry {
            if name == "escape" { focus(nil) } else if name == "tab" || entry.element.map(isBusy) != true { entry.key(name, back: extending) }
            return
        }
        if let child = keyboardChild { return child.key(name, modifiers: modifiers) }
        func addsLine(_ e: Element?) -> Bool { name == "enter" && modifiers & 5 != 0 && !command && e.map(Field.takesLines) == true }
        if !addsLine(painter.field?.element), let field = painter.field, let e = field.element, field.edit.marked == nil, let key = FieldTexts.key(e), pressed?(key.name, name, field.edit.selection) == true { return }
        if let field = painter.field, let e = field.element, field.edit.marked == nil, let taken = documentTakes(name, typedInto: e, modifiers: modifiers) {
            guard !taken, settleField(field) else { return }
        }
        if name == "tab", painter.field?.element?.kind != .codeField { return tab(back: extending) }
        if operate(name) { return }
        guard let field = painter.field, let e = field.element else { return page(name, back: extending) }
        if KeyEntry.holds(e) { return entryKey(name, e, modifiers: modifiers) }
        takeBoundText(field)
        let far = command && modifiers & 8 != 0
        if field.edit.marked != nil, name != "z" {
            edited(field) { if ["backspace", "escape"].contains(name) { $0.cancel() } else { $0.unmark() } }
            if ["backspace", "escape"].contains(name) { return }
        }
        if e.kind == .codeField, name != "escape" { return codeKey(name, e, field, modifiers: modifiers) }
        if !word, !command, !extending || name == "backspace", stepTokens(field, e, name) { return }
        let edit = field.edit, selection = edit.selection
        let layout = FieldLayout(e, type, field: field, texts: painter.texts)
        func left() -> Int { far ? layout.edge(edit.caret, end: false).offset : word ? field.word(from: edit.caret, forward: false) : edit.before(edit.caret) }
        func right() -> Int { far ? layout.edge(edit.caret, end: true).offset : word ? field.word(from: edit.caret, forward: true) : edit.after(edit.caret) }
        func move(_ offset: Int) { edited(field) { $0.place(offset, extending: extending) } }
        func move(to spot: FieldSpot) {
            field.place(spot, extending: extending)
            refresh(field)
            tellHost(field)
        }
        func step(_ lines: Int) {
            move(to: layout.step(extending ? edit.caret : lines < 0 ? selection.lowerBound : selection.upperBound, lines: lines))
        }
        let steps = selection.isEmpty || extending || word || far
        var name = name
        if name == "left" || name == "right", !far {
            if steps, !word, let spot = layout.beside(edit.caret, right: name == "right") { return move(to: spot) }
            if layout.isRightToLeft(at: edit.caret) { name = name == "left" ? "right" : "left" }
        }
        switch name {
        case "enter" where addsLine(e): edited(field) { $0.replace(with: "\n", as: .typing) }
        case "enter":
            if !e.style.secretField.isEmpty { return submit(e, edit.text) }
            if let action = e.style.onTap {
                if !isBusy(e) { runtime.perform(action: action, on: e, arguments: [.string(edit.text)], directInput: true) }
                return
            }
            if !Field.takesLines(e) { returned?() } else if !command { edited(field) { $0.replace(with: "\n", as: .typing) } }
        case "backspace":
            if removes(e, before: edit) { return }
            edited(field) { $0.replace(selection.isEmpty ? left()..<edit.caret : selection, with: "", as: .deleting) }
        case "delete": edited(field) { $0.replace(selection.isEmpty ? edit.caret..<right() : selection, with: "", as: .deleting) }
        case "left": move(steps ? left() : selection.lowerBound)
        case "right": move(steps ? right() : selection.upperBound)
        case "home", "up", "end", "down":
            let back = name == "home" || name == "up"
            #if os(Windows)
            if command, edit.multiline, name == "up" || name == "down" {
                let text = edit.text
                let at = String.Index(utf16Offset: edit.caret, in: text)
                let newline = back
                    ? text[..<at].dropLast().lastIndex(where: \.isNewline)
                    : text[at...].firstIndex(where: \.isNewline)
                if let newline { return move(text.index(after: newline).utf16Offset(in: text)) }
            }
            #endif
            guard !command else { return move(back ? 0 : edit.length) }
            if name == "up" || name == "down" { return step(back ? -1 : 1) }
            move(to: layout.edge(extending ? edit.caret : back ? selection.lowerBound : selection.upperBound, end: !back))
        case "pageup": step(-layout.page)
        case "pagedown": step(layout.page)
        case "escape": escape(field)
        case "a": edited(field) { $0.select(0..<edit.length) }
        case "c", "x":
            guard !Field.secret(e), !selection.isEmpty, Self.copyVisible(edit.selected) else { return }
            if name == "x" { edited(field) { $0.replace(selection, with: "") } }
        case "z": edited(field) { edit in
            if extending { edit.redo() } else { edit.revert() }
        }
        default: break
        }
    }

    private func tab(back: Bool, fieldsOnly: Bool = false) {
        session.realizeAllRows(containing: Self.tabKinds)
        let current = painter.field?.element ?? painter.timeEntry?.element ?? focused
        var stops: [Element] = []
        if fieldsOnly {
            forEachVisibleField(forTab: true) { if !$0.style.disabled || $0 === current { stops.append($0) } }
        } else {
            stops = tabStops(keeping: current)
        }
        guard let next = LoomFocusTraversal.next(in: stops, after: current, forward: !back) else { return }
        focusControl(next)
        if !fieldsOnly, let field = painter.field, let e = field.element, !Field.takesKeys(e) { selectAllText(in: field) }
    }

    func focusControl(_ next: Element) {
        if next.kind == .timePicker {
            focus(next, field: 0)
        } else if Field.takes(next) {
            focus(next)
        } else {
            focus(nil)
            focused = next
            loom_host_redraw()
        }
        unrevealed = next
    }

    private var menuScreen: Screen? { painter.hostMenu != nil || painter.menu?.isReady == true ? self : nested.values.lazy.compactMap(\.menuScreen).first }

    private var openPanel: AnyObject? { top.menuScreen.flatMap { $0.painter.hostMenu ?? $0.painter.menu?.panel } }

    func accessNodes(readsSensitive: Bool = loom_access_screen_reader(), in area: CGRect? = nil) -> [Access.Node] {
        if let screen = menuScreen, let nodes = screen.painter.hostMenu?.accessNodes(for: screen) ?? screen.painter.menu?.accessNodes(for: screen) { return nodes }
        let current = focused ?? painter.field?.element ?? painter.timeEntry?.element, shown = placement.bounds(CGRect(origin: .zero, size: size))
        var nodes = Access(screen: self, type: type, field: painter.field, timeEntry: painter.timeEntry, focus: current, texts: painter.texts, strings: environment.strings, readsSensitive: readsSensitive,
                           hidesText: sequence(first: self, next: \.parent).contains(where: \.isSecret), leavesOut: hostLeavesOut, place: { self.stableLayer($0).then(self.placement) },
                           embedded: { $0.kind == .media ? self.nested[Painter.source($0)].flatMap { $0.isOutsideAccess ? nil : $0 } : nil }).nodes(runtime.root, in: area?.intersection(shown) ?? shown)
        for index in nodes.indices where nodes[index].screen === self && !nodes[index].frame.isEmpty && !takesAccess(CGPoint(x: nodes[index].frame.midX, y: nodes[index].frame.midY)) { nodes[index].frame = .zero }
        if let viewRole {
            nodes.insert(Access.Node(element: runtime.root, screen: self, role: Access.Role(viewRole), frame: area?.intersection(shown) ?? shown, label: viewLabel ?? "", panel: self), at: 0)
        }
        if !nested.isEmpty { Access.joinHosts(&nodes) }
        if !nodes.contains(where: \.focused), let current {
            for e in sequence(first: current, next: \.parent) {
                let own = nodes.indices.filter { nodes[$0].element === e && nodes[$0].link == nil }
                guard let index = own.first(where: { nodes[$0].on == true }) ?? own.first else { continue }
                nodes[index].focused = true
                break
            }
        }
        return nodes
    }

    func release(except screen: Screen) {
        if screen !== self {
            focus(nil)
            releaseKeys()
        }
        for child in nested.values { child.release(except: screen) }
    }

    func perform(_ node: Access.Node, _ action: Access.Action, value: Double, text: String) {
        guard node.panel === openPanel else { return }
        if node.panel != nil {
            if node.enabled || action == .reveal { node.act?(action, value) }
            return loom_host_redraw()
        }
        let e = node.element, s = e.style
        guard LoomFocusTraversal.isVisible(e, in: runtime, forTab: false), !isBusy(e) else { return }
        loom_host_redraw()
        if action == .reveal {
            if e.kind == .tokenField {
                let token = token(node)
                guard token != nil || node.part == 0 else { return }
                type.tokens(e).reveal(token, in: e)
            }
            if e.kind == .segments, node.role == .radioButton {
                if painter.scrollsTitles(e) { painter.strip(e).reveal(Int(node.part)) }
                return reveal(e, segmentFrames(of: e).dropFirst(Int(node.part)).first)
            }
            let links = node.role == .link && node.part > 0 ? type.links(e).map(\.frame) : [], index = Int(node.part) - 1
            return reveal(e, links.indices.contains(index) ? links[index] : nil)
        }
        if action == .press || action == .menu, node.enabled, !s.disabled, !hostShows(e) { return }
        if let link = node.link, action == .press {
            guard node.enabled, !s.disabled else { return }
            return open(e, link)
        }
        guard !s.disabled || (action == .press && s.onTap != nil) else { return }
        if e.kind == .timePicker { return adjust(e, Int(node.part) - 1, action, to: value) }
        if e.kind == .codeField { return action == .focus && node.part > 0 ? focus(e, cell: Int(node.part) - 1) : () }
        switch action {
        case .press:
            if let press = s.onAccessibilityPress { return runtime.perform(action: press, on: e, directInput: true) }
            guard Self.interactive(e) else { return }
            if e.kind == .searchField { return focus(e) }
            if e.kind == .tokenField, node.part > 0 { return token(node).map { choose($0, of: e) } ?? () }
            let middle = window(e).apply(CGPoint(x: e.frame.width / 2, y: e.frame.height / 2))
            if e.kind == .segments {
                guard node.role == .radioButton, let segment = segmentFrames(of: e).dropFirst(Int(node.part)).first else { return }
                menuPoint = layer(e).apply(CGPoint(x: segment.midX, y: segment.midY))
                return pick(e, Int(node.part))
            }
            activate(e, window(e).inverse?.apply(middle) ?? .zero, middle, 0, flipping: e.kind == .toggle ? e : nil)
        case .menu:
            guard let menu = s.onMenu,
                  let area = e.kind == .segments ? segmentFrames(of: e).dropFirst(Int(node.part)).first : CGRect(origin: .zero, size: e.layerFrame.size) else { return }
            let middle = layer(e).apply(CGPoint(x: area.midX, y: area.midY))
            showMenu(e, menu, window(e).inverse?.apply(middle) ?? .zero, middle)
        case .increment, .decrement:
            let up = action == .increment
            if let adjust = s.onAccessibilityAdjust { return runtime.perform(action: adjust, on: e, arguments: [.bool(up)], directInput: true) }
            step(e, by: up ? 1 : -1)
        case .focus:
            if Field.takes(e) { focus(e) }
            if e.kind == .tokenField, let field = painter.field, field.element === e {
                field.token = nil
                reveal(field)
            }
        case .edit:
            if KeyEntry.holds(e) { return enter(e, KeyEntry.text("set", value.isFinite ? String(value) : text)) }
            if !Field.takes(e) { return value.isFinite ? step(e, to: value) : () }
            focus(e)
            if let field = painter.field, field.element === e {
                let input = value.isFinite ? String(value) : text
                edited(field) { $0.unmark(); $0.replace(0..<$0.length, with: e.kind == .searchField ? LoomSingleLine.flattened(input) : input) }
            }
        case .select:
            guard let (anchor, caret) = node.text?.spots(text), painter.field?.element !== e || painter.field?.edit.marked == nil else { return }
            focus(e)
            guard let field = painter.field, field.element === e else { return }
            field.place(field.whole(anchor))
            field.place(field.whole(caret), extending: true)
            refresh(field)
            onFieldSync?(field, true)
        case .named:
            let moves = rowMoves(e), names = Access.names(e), swipes = Access.swipes(e), charts = chartSteps(e)
            guard let position = Int(exactly: value), node.names.indices.contains(position), moves.map(\.name) + names.map(\.name) + swipes.map(\.title) + charts.map(\.name) == node.names else { return }
            if moves.indices.contains(position) { return moveRow(of: e, by: moves[position].offset) }
            let index = position - moves.count
            if names.indices.contains(index) {
                guard let named = s.onAccessibilityAction else { return }
                runtime.perform(action: named, on: e, arguments: [.int(names[index].index)], directInput: true)
            } else if swipes.indices.contains(index - names.count) {
                guard let row = Access.swipeRow(e), let action = row.style.onReveal else { return }
                runtime.perform(action: action, on: row, arguments: [.string(swipes[index - names.count].id)], directInput: true)
            } else {
                let step = charts[index - names.count - swipes.count].step
                if case let .series(series) = step { return legendTarget(e).toggle(index: series).map { showSeries($0, in: e) } ?? () }
                if let range = ChartState.of(e).range(after: step) { choose(range, in: e) }
            }
        case .reveal: break
        }
    }

    private func adjust(_ e: Element, _ index: Int, _ action: Access.Action, to value: Double) {
        guard LoomTimeValue(e.style.markers).fields.indices.contains(index) else { return }
        if action == .focus { return focus(e, field: index) }
        let entry = [painter.timeEntry, adjusted].compactMap { $0 }.first { $0.element === e } ?? TimeEntry(e, index: index, session: 0)
        adjusted = entry
        if let time = entry.adjust(index, action, to: value) { change(e, time) }
    }

    func step(_ e: Element, by direction: Int) {
        if e.kind == .stepSlider { return chooseStep(Double(shownStep(e) + direction), in: e) }
        let s = e.style
        let increment = s.step.flatMap { $0 > 0 ? $0 : nil } ?? (s.maxValue - s.minValue) / 20
        step(e, to: currentValue(s) + Double(direction) * increment, relative: true)
    }

    private func step(_ e: Element, to value: Double, relative: Bool = false) {
        let s = e.style
        if e.kind == .stepSlider {
            chooseStep(value, in: e)
        } else if e.kind == .slider {
            let current = currentValue(s)
            var next = max(s.minValue, min(s.maxValue, value))
            if next > s.minValue, next < s.maxValue, let step = s.step, step > 0 {
                let snapped = s.minValue + ((next - s.minValue) / step).rounded() * step
                let tolerance = min(step, s.maxValue - s.minValue) * 1e-9
                if s.maxValue - next <= tolerance {
                    next = s.maxValue
                } else if !relative || abs(snapped - next) <= tolerance {
                    next = min(s.maxValue, snapped)
                }
            }
            if next != current { change(e, .double(next)) }
        }
    }

    func reveal(_ e: Element, _ part: CGRect? = nil, pages: Bool = true) {
        var parent = e.parent
        while let scroll = parent {
            defer { parent = scroll.parent }
            guard scroll.kind.isScroll, pages || !scroll.isPager else { continue }
            land(scroll)
            guard let back = window(scroll).inverse else { continue }
            let frame = part.map(layer(e).then(back).bounds) ?? window(e).then(back).bounds(CGRect(origin: .zero, size: e.frame.size)), size = scroll.frame.size
            let top = max(0, scroll.contentInsetTop), bottom = size.height - max(0, scroll.contentInsetBottom)
            let room = top < bottom ? (top: top, bottom: bottom) : (top: 0, bottom: size.height)
            func step(_ low: CGFloat, _ high: CGFloat, _ from: CGFloat, _ to: CGFloat) -> CGFloat { low < from ? low - from : high > to ? min(high - to, low - from) : 0 }
            if scroll.kind == .hscroll {
                scroll.scrollOffset.x = max(0, min(scroll.contentSize.width - size.width, scroll.scrollOffset.x + step(frame.minX, frame.maxX, 0, size.width)))
            } else {
                scroll.scrollOffset.y = max(0, min(scroll.maxScrollOffset, scroll.scrollOffset.y + step(frame.minY, frame.maxY, room.top, room.bottom)))
                scroll.sticksToBottom = scroll.scrollOffset.y >= scroll.maxScrollOffset - 0.5
            }
        }
    }

    private func scrollForKeys() -> Element? {
        func scrolls(_ e: Element) -> Bool { e.kind == .scroll && e.maxScrollOffset > 0 }
        if let (e, _) = hit(runtime.root, pointer ?? CGPoint(x: size.width / 2, y: size.height / 2), { e, _ in scrolls(e) }) { return e }
        func first(in e: Element) -> Element? {
            if scrolls(e) { return e }
            if e.isPager {
                let pages = e.layoutChildren
                return pages.indices.contains(e.selectedPage) ? first(in: pages[e.selectedPage]) : nil
            }
            for (child, look) in painter.shownChildren(e) where !look.hidden { if let found = first(in: child) { return found } }
            return nil
        }
        return painter.look(runtime.root).hidden ? nil : first(in: runtime.root)
    }

    private func page(_ name: String, back: Bool) {
        guard let e = scrollForKeys() else { return }
        let page = e.pageDistance
        let steps: [String: CGFloat] = ["up": -40, "down": 40, "pageup": -page, "pagedown": page, "space": back ? -page : page, "home": -.greatestFiniteMagnitude, "end": .greatestFiniteMagnitude]
        guard let step = steps[name] else { return }
        scrollActions.cancel(e)
        e.scrollOffset.y = min(max(0, e.scrollOffset.y + step), e.maxScrollOffset)
        e.sticksToBottom = e.scrollOffset.y >= e.maxScrollOffset - 0.5
        painter.scrolled = (e, clock.now)
    }
}

#if os(Linux) || os(Windows)
extension Screen: LoomSecretFieldHost {
    func secretField(_ name: String) -> LoomSecretField {
        guard !name.isEmpty else { return LoomSecretField() }
        if let input = secretInputs[name] { return input.field }
        let field = LoomSecretField()
        bindSecretField(name, field)
        return field
    }

    func bindSecretField(_ name: String, _ field: LoomSecretField) {
        guard !name.isEmpty, secretInputs[name]?.field !== field else { return }
        if let previous = secretInputs[name] { previous.field.detach(previous) }
        secretInputs[name] = DesktopSecretInput(screen: self, name: name, field: field)
        if shown && !drawing { syncInputs() }
    }

    func search(in e: Element) -> LoomSurfaceSearch? {
        guard e.kind == .searchField else { return nil }
        let field = painter.field.flatMap { $0.element === e ? $0 : nil }
        return LoomSurfaceSearch(field?.edit.text ?? painter.texts.text(e), isOpen: field != nil || painter.texts.search(e) != nil, isResponder: field != nil)
    }

    func setSearchText(_ text: String, in e: Element) {
        guard let current = search(in: e), current.text != text else { return }
        let field = painter.field.flatMap { $0.element === e ? $0 : nil } ?? Field(e, texts: painter.texts, session: 0, since: clock.now)
        edited(field) { $0.replace(0..<$0.length, with: text) }
        if painter.texts.search(e) != nil { painter.texts.keepSearch(field, in: runtime) }
    }

    func closeSearch(in e: Element) {
        guard let current = search(in: e) else { return }
        setSearchText("", in: e)
        if current.isResponder { return focus(nil) }
        guard current.isOpen else { return }
        painter.texts.forgetSearch(e)
        reportFocus(e, focused: false, responder: false)
    }
}
#endif
