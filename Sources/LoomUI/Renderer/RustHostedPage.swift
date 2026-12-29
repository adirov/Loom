#if LOOM_PORTABLE && !os(Android)
import CLoomBridge
import CLoomHost
import Foundation
import LoomBridge
import LoomCore
import LoomGeometry
@_spi(LoomDesktop) import LoomUI

final class RustHostedPage: ElementBodies, HostTextCache {
    static let rustOnly = LoomSwiftTrial.rustOnly
    static var isOn = ProcessInfo.processInfo.environment["TG_RUST_UI_PAGES"] != "0"
    private struct Opening: Equatable { let page: UInt64?, theme: Int, isDark: Bool, locale: String }
    struct Surface: Equatable {
        let size: CGSize, scale: Double; var flags: Int; let resources: Int, below: CGFloat, fields: [Value], indicator: Value?, spoken: String?
        func values(_ now: Double, _ names: Value? = nil) -> [Value] {
            let grid = RenderWindows.current.grid(density: scale)
            let extra = below > 0 ? [names ?? .null, indicator ?? .null, .double(Double(below))] : indicator.map { [names ?? .null, $0] } ?? names.map { [$0] } ?? []
            return [.double(Double(size.width)), .double(Double(size.height)), .double(now), .double(Double(grid.factor)), .double(Double(grid.backing)), .int(flags), .null, .int(resources)] + fields + extra
        }
    }
    struct RowRules: Equatable { var fades = false, suppressesMotion = false, isRigid = false, backdrop: String? }
    private(set) var now = 0.0, hasRow = false, hasTab = false
    private var holdsTab = false { didSet { if holdsTab != oldValue { TabGroup.holdHand(holdsTab) } } }
    private let swipes: RowSwipes
    private(set) var usesSwipes = false, holdsSwipes = true, isSwiping = false
    private var held: LoomRustSwipe.Held?
    var rowRules = RowRules() { didSet { if rowRules != oldValue { sendRowRules() } } }

    private let clock: Clock
    private var runtime: LoomRustSession?
    fileprivate var session: LoomRustSession? { runtime?.handle?.id == opening?.page ? runtime : nil }
    private var opening: Opening?, colors = Value.null, wallpaper: (mode: LoomWallpaperMode?, phase: Int) = (nil, 0)
    private var artworkSession = loom_image_session(), artworkSlots: [String: (id: UInt32, seenAt: UInt)] = [:], artworkFrame: UInt = 0
    private var sentTextVersion: UInt64?
    private let retiredLock = NSLock()
    private var retiredHostTexts: [String] = []
    private(set) var needsHostTexts = false
    private var page: LoomBridgeObject? { session?.handle }
    func focusTakes(_ name: String) -> Bool? { page?.focusTakes(name) }
    private(set) var keyTarget: Element?
    func followKeys() { keyTarget = target([.string("keyboardFocus")]) }
    var isAwake = true
    private var landing: [ElementLink] = [], skipsEntrances = false, pulsed: [(row: ElementLink, start: Double)] = []
    private var concealed: [ElementLink] = [], hasAirborne = false, concealsAgain = false, holds: [(element: ElementLink?, at: Double)] = []
    private var heldPagers: [ObjectIdentifier: Bool] = [:], pagerStepped = false
    private var pinTable: (scroll: Int, table: (LoomPinRows, [CGFloat]))?
    private var pins: [UInt64: Element] = [:], pinEntriesRead: [LoomRowPinEntry]?
    final class RowGhost {
        fileprivate let id: Int
        fileprivate weak var page: RustHostedPage?
        fileprivate init(_ id: Int, _ page: RustHostedPage) { (self.id, self.page) = (id, page) }
        deinit { page?.drop([id]) }
    }
    private var slides: [(row: ElementLink, move: [Value])] = [], ghosts: [AnyHashable: (row: Int, until: Double)] = [:], hasTurned = false, slotsMoved = false, raised: [Set<Value>] = [], given: [String: [Value]] = [:], followed: Double??
    private var uncovered: [ObjectIdentifier: Double] = [:], hasStepped = false
    private(set) var isMoving = false, clearsTokens = false, deadline = Double.infinity
    private(set) var listsMoved = false, scrollGeneration = 0, scrolls: [LoomRustScroll] = [], surface: Surface?
    private var rowCounts: [ObjectIdentifier: Int] = [:]
    private(set) var raisedScrolls: [ObjectIdentifier] = []
    private(set) var pulled: [Element] = [], turnedList: LoomRustPlace?
    var holdsLists: Bool { (hasRow || !isAwake) && !scrolls.isEmpty }
    var isPulled: Bool { scrolls.contains { $0.isPulled } }
    var scrollOffset: CGPoint? { scrolls.first?.offset }

    var handle: UInt64? { page?.id }

    func takesDrops() -> Bool { observe([.string("takesDrops")])?.firstFlag == true }

    func drop(_ contents: LoomDropContents, phase: String, at point: CGPoint) -> Bool {
        guard let session, settle() else { return false }
        let taken = session.drop(contents, phase: phase, at: point)
        _ = readMotion()
        return taken
    }

    init(_ clock: Clock, _ swipes: RowSwipes) {
        (self.clock, self.swipes) = (clock, swipes)
        swipes.forgetRust()
    }

    deinit {
        if holdsTab { TabGroup.holdHand(false) }
        session?.stopPageRows()
        if artworkSession == loom_image_session() { artworkSlots.values.forEach { loom_image_close($0.id) } }
    }

    func stableArtworks(_ raw: [String: UInt32]) -> [String: UInt32]? {
        artworkFrame &+= 1
        let session = loom_image_session()
        if artworkSession != session { (artworkSession, artworkSlots) = (session, [:]) }
        var stable: [String: UInt32] = [:]
        for (name, source) in raw {
            let id = loom_image_preserve(source, artworkSlots[name]?.id ?? 0)
            guard id != 0 else { return nil }
            artworkSlots[name] = (id, artworkFrame)
            stable[name] = id
        }
        return stable
    }

    func retireArtworkSlots() {
        guard artworkFrame >= 120, artworkSession == loom_image_session() else { return }
        for (name, slot) in artworkSlots where slot.seenAt <= artworkFrame - 120 {
            loom_image_close(slot.id)
            artworkSlots[name] = nil
        }
    }

    private static func opening(_ runtime: LoomRustSession, _ palette: Palette, _ theme: Int) -> Opening {
        Opening(page: runtime.handle?.id, theme: theme, isDark: palette.isDark, locale: runtime.environment?.localized("Language.Name") ?? "")
    }

    func shows(_ runtime: LoomRustSession, _ palette: Palette, _ theme: Int) -> Bool { page != nil && opening == Self.opening(runtime, palette, theme) }

    func remove(_ id: String, through generation: UInt64) {
        retiredLock.withLock { if !retiredHostTexts.contains(id) { retiredHostTexts.append(id) } }
    }

    func update(_ runtime: LoomRustSession, palette: Palette, theme: Int, type: Typesetter, names: (version: UInt64, list: Value)?, hostText: (String) -> HostedText?, size: CGSize, scale: Double, time: Double, flags: Int, insets: (top: CGFloat, bottom: CGFloat)?, pause: Value = .null, layout: () -> Void) -> Bool {
        defer { if let page { loom_frames_never_key(page.id, (runtime.delegate as? Screen)?.hostingView?.window?.canBecomeKey == false) } }
        let forward = time >= now
        now = time
        let next = Self.opening(runtime, palette, theme)
        let opens = page == nil || next != opening, spoken = (runtime.delegate as? Screen)?.hostingView?.accessibilityRowID
        if spoken != surface?.spoken || opens && spoken != nil,
           runtime.handle?.observe([.string("keepSpokenRow"), .string(spoken ?? "")]) == nil { return false }
        let namesToSend = opens || names?.version != sentTextVersion ? names?.list : nil
        sentTextVersion = names?.version
        let fields = Value.list([.double(Double(type.textFieldInset)), .bool(type.alignsTextFieldsByWritingDirection), .bool(type.secrets.isEmpty)])
        let nextSurface = Surface(size: size, scale: scale, flags: flags, resources: runtime.layoutRevision &+ type.imageRevision, below: (runtime.delegate as? Screen)?.painter.below ?? 0, fields: [
            insets.map { .double(Double($0.top)) } ?? .null, insets.map { .double(Double($0.bottom)) } ?? .null, .list([]), fields, pause
        ], indicator: LoomScrollIndicator.style.map { style in
            let tint = LoomScrollIndicator.color(dark: palette.isDark, style: style).flatMap(Ink.init)
            let geometry: [CGFloat?] = [style.width, LoomScrollIndicator.width(expanded: true, style: style), style.inset, style.radius, style.top, style.bottom]
            return .list(geometry.map { $0.map { Value.double(Double($0)) } ?? .null } + [.double(LoomScrollIndicator.holdTime(style: style)), .double(LoomScrollIndicator.fadeTime(style: style)), tint.map { Value.list($0.channels.map(Value.double)) } ?? .null])
        }, spoken: spoken)
        guard next.page != nil, runtime.leasePageRows(runtime.pageResourceLists ?? []) else { return false }
        if opens {
            let glass = ["glassBase": nil, "glassBaseLight": "light", "glassBaseDark": "dark"].compactMapValues { palette.baseGlassTint($0) }
            (colors, wallpaper) = (.record(palette.colors.merging(glass) { $1 }.mapValues { ink in .list([ink.r, ink.g, ink.b, ink.a].map { .double(min(1, max(0, $0))) }) }), (nil, 0))
            if page != nil, next.page == opening?.page {
                guard step(nextSurface, [], [], namesToSend, theme: (colors, .null)) else { return false }
                opening = next
                return giveHostTexts(hostText) && hang(palette)
            }
            if self.runtime != nil { wake(layout); swipes.forgetRust(); holdsSwipes = true }
            retiredLock.withLock { retiredHostTexts.removeAll() }
            return open(runtime, next, nextSurface, namesToSend) && settle(restoring: true) && giveHostTexts(hostText) && hang(palette)
        }
        let dropped = retiredLock.withLock { let list = retiredHostTexts; retiredHostTexts.removeAll(); return list }
        if !dropped.isEmpty {
            guard observe([.string("dropHostTexts"), .list(dropped.map(Value.string))]) != nil else { return false }
            needsHostTexts = true
        }
        guard page != nil, settle(nextSurface), namesToSend != nil || giveHostTexts(hostText), hang(palette) else { return false }
        if forward, namesToSend == nil, session?.dirty == false, nextSurface == surface, !isMoving, !needsHostTexts, deadline > time { return true }
        return step(nextSurface, [], [], namesToSend) && giveHostTexts(hostText) && hang(palette)
    }

    func giveHostTexts(_ fetch: (String) -> HostedText?) -> Bool {
        for _ in 0 ..< 8 where needsHostTexts {
            guard var reader = observe([.string("neededHostTexts")]),
                  let batch: [Value] = reader.items(minimum: 12, { input in
                      guard let name = input.text(), let raw = input.integer(8) else { return nil }
                      return fetch(name)?.rustPacket(id: name, generation: Int64(bitPattern: raw)) ?? .list([.string(name), .int(Int(truncatingIfNeeded: raw)), .int(2)])
                  }), reader.isAtEnd else { return false }
            if batch.isEmpty { needsHostTexts = false; return true }
            guard observe([.string("hostTextLayouts"), .list(batch)]) != nil, tick() else { return false }
        }
        return true
    }

    private func hang(_ palette: Palette) -> Bool {
        guard let surface, runtime?.document.uses(.gradient) == true, observe([.string("needsWallpaper")])?.firstFlag == true, palette.wallpaper() != wallpaper else { return true }
        wallpaper = palette.wallpaper()
        return step(surface, [], [], theme: (colors, LoomWallpaperMode.packet(wallpaper)))
    }

    typealias PresentedArt = (name: String, place: Affine, size: CGSize, opacity: Double, projected: Bool)
    func presentedArt() -> [PresentedArt]? {
        guard var reply = observe([.string("presentedArt")]) else { return nil }
        var result: [PresentedArt] = []
        while !reply.isAtEnd {
            guard let name = reply.text(), let a = reply.double(), let b = reply.double(), let c = reply.double(), let d = reply.double(),
                  let x = reply.double(), let y = reply.double(), let size = reply.size(), let opacity = reply.double(), let projected = reply.byte() else { return nil }
            result.append((name, Affine(a: a, b: b, c: c, d: d, tx: x, ty: y), size, opacity, projected != 0))
        }
        return result
    }

    struct Presentation {
        let frame: CGRect, opacity: Double, x: Double, y: Double, fill: Ink, covers: Bool, moves: Bool, sx: Double, border: Double, radii: Radii
        let side: Double?, trim: Double?, maskWidth: Double?, blur: Double?, radius: Double?, shadow: Float?, shadowX: Double?
        let reveal: Double?, letters: Double?, maskEnd: Double?, path: [Double]?, mask: [Double]?
    }

    func presentation(_ id: String, letters: Int = 0) -> Presentation? {
        guard var data = observe([.string("presentation"), .string(id), .int(letters)]), let frame = data.rect(), let opacity = data.double(),
              let x = data.double(), let y = data.double(), let r = data.double(), let g = data.double(), let b = data.double(), let a = data.double(),
              let covers = data.byte(), let moves = data.byte(), let sx = data.double(), let border = data.double(),
              let tl = data.double(), let tr = data.double(), let br = data.double(), let bl = data.double(), let smooth = data.byte() else { return nil }
        var radii = Radii(tl, isSmooth: smooth != 0)
        (radii.tr, radii.br, radii.bl) = (tr, br, bl)
        func field() -> Double? { data.byte() == 1 ? data.double() : nil }
        func path() -> [Double]? {
            guard let count = data.count(), count > 0 else { return nil }
            return (0..<count).compactMap { _ in data.double() }
        }
        return Presentation(frame: frame, opacity: opacity, x: x, y: y, fill: Ink(r, g, b, a), covers: covers != 0, moves: moves != 0, sx: sx, border: border, radii: radii,
                            side: field(), trim: field(), maskWidth: field(), blur: field(), radius: field(), shadow: field().map(Float.init), shadowX: field(),
                            reveal: field(), letters: field(), maskEnd: field(), path: path(), mask: path())
    }

    func ringFraction(_ id: String) -> Double? { var reply = observe([.string("ringFraction"), .string(id)]); return reply?.double() }
    var nextWake: Double? { var reply = observe([.string("frameWake"), .double(now)]); return reply?.double() }

    func pictureClip(_ name: String, inPage: Bool = false) -> CGRect? { var reply = observe([.string(inPage ? "pictureClipInPage" : "pictureClip"), .string(name)]); return reply?.rect() }

    func tabMarker() -> TabGroup.Marker? {
        guard var r = observe([.string("tabMarker")]), r.byte() != nil, let frame = r.rect(), let radius = r.double(), let pill = r.double(), let plate = r.double(),
              let pickup = r.rect(), let corner = r.double(), let opacity = r.double() else { return nil }
        return .init(frame: frame, pill: pill, plates: [(frame, radius, plate), (pickup, corner, opacity)], moves: isMoving)
    }

    typealias ParticleFrame = (id: UInt64, runs: Int, sources: Int, cells: [Int], sparks: [Spark], names: [String], sides: [Double], additive: Bool)
    func particles(_ index: Int = 0) -> ParticleFrame? {
        guard var reply = observe([.string("particles"), .int(index)]), let id = reply.integer(8), let runs = reply.count(), let sources = reply.count(), let additive = reply.byte(), let count = reply.count() else { return nil }
        var cells: [Int] = [], sparks: [Spark] = [], names: [String] = [], sides: [Double] = []
        for _ in 0..<count {
            guard let name = reply.text(), let side = reply.double() else { return nil }
            names.append(name)
            sides.append(side)
        }
        while !reply.isAtEnd {
            guard let cell = reply.double(), let x = reply.double(), let y = reply.double(), let scale = reply.double(), let turn = reply.double(),
                  let r = reply.double(), let g = reply.double(), let b = reply.double(), let a = reply.double() else { return nil }
            cells.append(Int(cell))
            sparks.append(Spark(x: x, y: y, scale: scale, turn: turn, ink: Ink(r, g, b, a)))
        }
        return (id, runs, sources, cells, sparks, names, sides, additive != 0)
    }

    var gameStats: (count: Int, drawn: Int, pending: Bool, requests: Int)? {
        guard var r = observe([.string("gamePictures")]), let n = r.count(), let draws = r.integer(8), let pending = r.byte(), let requests = r.count() else { return nil }
        return (n, Int(draws), pending != 0, requests)
    }

    func sceneUsage(redraw: Bool) -> (UInt64, Int)? {
        guard var answer = observe([.string("sceneUsage"), .bool(redraw)]), let turn = answer.integer(8), let count = answer.count() else { return nil }
        if redraw { session?.dirty = true }
        return (turn, count)
    }

    var particleLayer: UInt64? { var answer = observe([.string("particleLayer")]); return answer?.integer(8) }
    var fillDraws: UInt64? { var answer = observe([.string("fillDraws")]); return answer?.integer(8) }
    var hasTransitions: Bool { observe([.string("transitioning")])?.firstFlag == true }
    var hasLeavingViews: Bool { observe([.string("leaving")])?.firstFlag == true }

    func advanceSlots(at time: Double) -> Bool {
        defer { slotsMoved = false }
        if let screen = runtime?.delegate as? Screen, screen.painter.scrollPaths != nil, !followPage(screen) { return false }
        guard let surface, session?.dirty == true || isMoving, Self.rustOnly else { return slotsMoved }
        now = time
        return step(surface, [], [])
    }

    fileprivate func giveGradientSpaces(stepping: Bool = false) -> Bool {
        guard let spaces = (runtime?.delegate as? Screen)?.hostingView?.gradientSpaces, let session,
              spaces.revision != (session.gradientSpaces?.revision ?? (0, 0)) else { return true }
        let names = spaces.registrations.map { space in
            Value.list([.string(space.name), .double(Double(space.offset)), .int(space.generation)])
        }
        guard observe([.string("gradientSpaces"), .int(spaces.revision.version), .list(names)]) != nil else { return false }
        session.gradientSpaces = (spaces.revision, { [weak spaces] in spaces?.color(in: $0) })
        return stepping || tick()
    }

    func follow(_ runtime: LoomRustSession) {
        runtime.deferFlushForRust()
        if let surface { _ = step(surface, [], []) }
    }

    private func step(_ next: Surface, _ events: [Value], _ scrolls: [Value], _ names: Value? = nil, theme: (Value, Value)? = nil) -> Bool {
        guard let session, giveGradientSpaces(stepping: true) else { return false }
        if skipsEntrances, !events.isEmpty || session.dirty { skipsEntrances = false; _ = observe([.string("skipEntrances")]) }
        if let painter = (runtime?.delegate as? Screen)?.painter, painter.followsPointer {
            painter.followsPointer = false
            _ = observe([.string("followPointer")])
        }
        (surface, hasStepped, concealsAgain, pinTable, pinEntriesRead) = (next, true, true, nil, nil)
        guard events.allSatisfy({ $0.asList.flatMap { session.deliver($0) } != nil }) else { return false }
        guard session.render(next.values(now, names), scrolls, theme: theme) else { return false }
        if keyTarget != nil { followKeys() }
        return readMotion()
    }

    func sendMediaEvents() -> Bool {
        guard let page, let surface else { return false }
        var events: [Value] = []
        while true {
            let next = loom_host_page_take_media_event(page.id), record: Value
            switch next.kind {
            case 1: record = LoomMediaPlaybackEvent.loaded(frames: Int(next.value))
            case 2: record = LoomMediaPlaybackEvent.reached(frame: Int(next.value))
            case 3: record = LoomMediaPlaybackEvent.looped(frame: Int(next.value))
            case 4: record = LoomMediaPlaybackEvent.ended(frame: Int(next.value))
            case 5: record = LoomMediaPlaybackEvent.failed()
            default: return !events.isEmpty && step(surface, events, [])
            }
            events.append(.list([.int(3), .int(Int(next.instance)), .int(36), .list([record])]))
        }
    }

    func send(_ events: [[Value]], at p: CGPoint, modifiers: UInt32, editor: Value? = nil, activation: ((Element) -> Void)? = nil) -> [UInt8]? {
        guard settle(), let page, var surface else { return nil }
        if events.first?.first == .int(0), runtime?.document.meta["tabGroup"] != nil, (GlassSetting.active == .gpui && TabGroup.lensEnabled()) != (surface.flags & 2048 == 0) {
            surface.flags ^= 2048
            guard step(surface, [], []) else { return nil }
        }
        let report = events.first?.first?.asInt.map { (0...7).contains($0) || (11...19).contains($0) && $0 != 17 || $0 == 21 } == true
        let at: [Value] = [.double(Double(p.x)), .double(Double(p.y)), .int(Int(modifiers))] + (report ? [.bool(true)] + (editor.map { [$0] } ?? []) : [])
        let packet = LoomRustPacket(.list([.list(surface.values(now)), .list([]), .list(at), .list(events.map { .list($0) })])).bytes
        (pinTable, pinEntriesRead) = (nil, nil)
        guard var data = try? page.use({ loom_page_input($0, packet, packet.count) }).bytes() else { return nil }
        if events.first?.first == .int(11), data.count > 5, data[4] & 2 != 0 {
            var copy = LoomRustReader(data, start: 5)
            if let text = copy.text() { _ = Screen.copyVisible(text) }
        }
        if let activation, let kind = events.first?.first?.asInt, kind == 0 || kind == 1, let e = target([.string("activation")]) { activation(e) }
        guard !report || session?.acceptInput(&data, events: events) == true else { return nil }
        if let kind = events.first?.first?.asInt, kind == 5 || kind == 26 || keyTarget != nil && [0, 4].contains(kind) { followKeys() }
        _ = readMotion()
        return data
    }

    func cursor(at p: CGPoint, pointsAtButtons: Bool) -> (kind: UInt32?, asksSwift: Bool)? {
        guard var shape = observe([.string("pointer"), .double(Double(p.x)), .double(Double(p.y)), .bool(pointsAtButtons)]),
              let asksSwift = shape.byte(), let kind = shape.integer(4) else { return nil }
        return (kind == UInt64(UInt32.max) ? nil : UInt32(kind), asksSwift == 1)
    }

    func places(_ runtime: LoomRustSession) -> [(element: Element, place: LoomRustPlace)] {
        let known = runtime.scrollElements(andTokenFields: true)
        return scrolls.compactMap { scroll in
            var same = known[scroll.node] ?? []
            if same.count > 1 || scrolls.contains(where: { $0.node == scroll.node && $0.instance != scroll.instance }) {
                same = handles(same).filter { $0.index == scroll.instance }.map(\.element)
            }
            return same.count == 1 ? (same[0], LoomRustPlace(same[0], scroll, in: runtime)) : nil
        }
    }

    // Chat reads the resting and displayed positions together, sometimes between wheel events.
    private var lastScroll: (link: ElementLink, model: CGPoint, offsets: (shown: CGPoint, goal: CGFloat?))?

    func scrollOffsets(of element: Element) -> (shown: CGPoint, goal: CGFloat?)? {
        guard element.kind.isScroll || element.kind == .tokenField, let runtime = session,
              LoomLazyAnchor.isAttached(element, in: runtime) else { return nil }
        if let lastScroll, lastScroll.link.element === element, lastScroll.model == element.scrollOffset { return lastScroll.offsets }
        let owner = element.scrollInstance.map { Value.int(Int(truncatingIfNeeded: $0)) } ?? path(element).map(Value.list)
        guard let owner, var reply = observe([.string("scrollOffsets"), owner]), let x = reply.double(), let y = reply.double() else { return nil }
        let offsets = (shown: CGPoint(x: x, y: y), goal: reply.double().map { CGFloat($0) })
        lastScroll = (element.link, element.scrollOffset, offsets)
        return offsets
    }

    private var glideOwner: (id: Int, index: Int)?
    private var glideLink: (id: Int, link: ElementLink)?

    var glideTarget: (element: Element, offset: CGFloat)? {
        // A list keeps its identity when rows arrive, but its index in the motion report can change.
        if glideOwner == nil, var answer = observe([.string("glideOwner")]), let id = answer.integer(8), let index = answer.count() {
            glideOwner = (Int(truncatingIfNeeded: id), index)
        }
        guard let runtime, let owner = glideOwner, let scroll = scrolls.first(where: { $0.instance == owner.index }) else { return nil }
        if let held = glideLink, held.id == owner.id, let element = held.link.element, LoomLazyAnchor.isAttached(element, in: runtime) {
            return (element, scroll.offset.y)
        }
        guard let element = element(owner.id, scroll.node) else { return nil }
        glideLink = (owner.id, element.link)
        return (element, scroll.offset.y)
    }

    private func ask(_ request: [Value]) -> [Value]? { var reader = observe(request); return reader?.values() }

    func handles(_ elements: [Element]) -> [(id: Int, index: Int, element: Element)] {
        var known: [ObjectIdentifier: [Value]] = [:]
        let paths = elements.compactMap { runtime?.pagePath(to: $0, &known).map(Value.list) }
        guard !paths.isEmpty, paths.count == elements.count, var reply = observe([.string("rowHandles"), .list(paths)]) else { return [] }
        return elements.compactMap { e in
            guard let id = reply.integer(8), let index = reply.count(), index != UInt32.max else { return nil }
            return (Int(truncatingIfNeeded: id), index, e)
        }
    }

    func target(_ query: [Value]) -> Element? {
        guard var r = observe(query), let id = r.integer(8), let node = r.count() else { return nil }
        return element(Int(truncatingIfNeeded: id), Int32(truncatingIfNeeded: node))
    }

    func element(_ id: Int, _ node: Int32) -> Element? {
        let matches = handles(runtime?.elements { $0.node == node }[node] ?? []).filter { $0.id == id }
        return matches.count == 1 ? matches[0].element : nil
    }

    func takeCalls(_ name: String) -> [(Element, Value)] {
        clearsTokens = clearsTokens && name != "cleared"
        return (ask([.string(name)]) ?? []).compactMap(LoomRustSwipe.Call.init).compactMap { call in element(call.id, call.node).map { ($0, call.argument) } }
    }

    func takeSwipes() {
        guard usesSwipes, !holdsSwipes else { return }
        guard isSwiping || !swipes.isEmpty else { holdsSwipes = true; return }
        guard let read = ask([.string("swipes")]).flatMap(LoomRustSwipe.read) else { return }
        (holdsSwipes, held) = (true, read.held)
        swipes.take(read.rows, held: held, root: runtime?.root) { element($0, $1) }
    }

    func followSwipes(wake: () -> Void) {
        guard usesSwipes, !holdsSwipes, let read = ask([.string("swipes")]).flatMap(LoomRustSwipe.read) else { return }
        held = read.held
        if read.rows.allSatisfy(swipes.holds) {
            swipes.take(read.rows, held: held, root: nil) { _, _ in nil }
        } else { wake() }
    }

    private func giveSwipes() -> Bool {
        guard usesSwipes, holdsSwipes, let session else { return false }
        holdsSwipes = false
        let rows = swipes.given { handles([$0]).first?.id }
        guard isSwiping || !rows.isEmpty else { return false }
        return session.request([.string("swipes"), .list(rows.map(\.value))]) != nil
    }

    func wake(_ layout: () -> Void) {
        defer { takeSwipes() }
        lastScroll = nil
        listsMoved = false
        runtime?.restoreDeferredFlush()
        let needsPlaces = holdsLists
        isAwake = true
        guard let runtime else { return layout() }
        if !needsPlaces { layout() }
        var positions = places(runtime)
        defer { rowCounts = Dictionary(uniqueKeysWithValues: positions.map { (ObjectIdentifier($0.element), $0.place.count) }) }
        guard needsPlaces else { return }
        pulled = []
        var adopted: Set<Int> = []
        for pass in 0 ..< 5 {
            var moved = false
            for case (let element, var place) in positions {
                if adopted.insert(place.instance).inserted {
                    let old = element.scrollOffset, known = element.kind == .scroll ? place.distance(deferred: false).map { element.scrollPosition - $0 }.flatMap { abs($0 - place.offset.y) > 0.01 ? $0 : nil } : nil
                    (runtime.delegate as? Screen)?.hostingView?.preservePendingScroll(element)
                    if element.overscroll != 0 { element.settleScroll(at: element.clampedScrollOffset(element.scrollPosition)) }
                    _ = element.adoptRustScroll(content: known == nil && !runtime.hasGeometryBindings ? place.content : element.contentSize, size: place.size, offset: CGPoint(x: element.isPager && heldPagers[ObjectIdentifier(element)] == true ? element.scrollOffset.x : place.offset.x, y: known ?? place.offset.y))
                    if element.scrollOffset != old {
                        element.touchToRoot()
                        moved = true
                    }
                    element.elasticOffsets = element.kind == .scroll ? place.pull != 0 : element.overscroll != 0
                    if element.elasticOffsets { pulled.append(element) }
                }
                guard pass > 0, element.kind == .scroll else { continue }
                if place.pull != 0 {
                    let target = place.pull + (place.pull > 0 ? element.furthestScrollOffset : 0)
                    if abs(element.scrollPosition - target) > 0.01 {
                        element.settleScroll(at: target)
                        element.touchToRoot()
                        moved = true
                    }
                } else if place.align(to: runtime.lazyForEaches, shift: 0, settled: {}) { moved = true }
            }
            if pass > 0, !moved { break }
            layout()
            positions = places(runtime)
        }
        for (element, _) in positions where element.kind == .hscroll { _ = element.takeRevealAnimation() }
    }

    func settle(_ next: Surface? = nil, restoring: Bool = false) -> Bool {
        if next == nil { now = (runtime?.delegate as? Screen)?.drawing == true ? clock.advanced : clock.now }
        let gave = giveSwipes()
        let saved = restoring ? (runtime?.delegate as? Screen)?.carried?.view : nil
        guard isAwake || gave || saved != nil else { return true }
        defer { (isAwake, rowCounts) = (false, [:]) }
        guard let surface = next ?? surface, let runtime, gave || !scrolls.isEmpty else { return true }
        if let saved {
            isAwake = true
            saved.restoreScrolls(in: runtime) { $0.scrollPosition = $1 }
            if let row = saved.row { _ = session?.request([.string("holdRow"), .null, row.key, .double(row.offset), .bool(true)]) }
        }
        let requests = holdsLists ? [] : places(runtime).compactMap { element, place -> Value? in
            guard !turnsItself(element), rowCounts[ObjectIdentifier(element)] ?? place.count == place.count, let request = place.request(deferred: false, holdsPull: true) else { return nil }
            return element.kind != .scroll && place.offset != element.scrollOffset && scrollOffsets(of: element)?.shown == element.scrollOffset ? nil : request
        }
        if requests.isEmpty, !gave, saved?.row == nil { return true }
        if !requests.isEmpty, restoring || (runtime.delegate as? Screen)?.painter.scrolled == nil { _ = observe([.string("restoreScroll")]) }
        return step(surface, [], requests)
    }

    private func open(_ runtime: LoomRustSession, _ next: Opening, _ surface: Surface, _ names: Value?) -> Bool {
        session?.stopPageRows()
        (self.runtime, self.surface, pins, pinEntriesRead, pinTable) = (nil, surface, [:], nil, nil)
        (slides, ghosts, hasTurned, raised, given, uncovered) = ([], [:], false, [], [:], [:])
        (usesSwipes, isSwiping, held, followed) = (runtime.document.uses(.reveal, .onSwipe), false, nil, nil)
        (concealed, hasAirborne, holds, landing, skipsEntrances, pulsed) = ([], false, [], [], false, [])
        (heldPagers, pagerStepped, keyTarget) = ([:], true, nil)
        if let painter = (runtime.delegate as? Screen)?.painter, !painter.reusesChildren || !painter.reusesRows { _ = runtime.handle?.observe([.string("listChildren"), .bool(painter.reusesChildren), .bool(painter.reusesRows)]) }
        guard runtime.render(surface.values(now, names), [], theme: (colors, .null)), runtime.handle?.id == next.page else { return false }
        (self.runtime, opening) = (runtime, next)
        if rowRules != RowRules() { sendRowRules() }
        return readMotion()
    }

    private func sendRowRules() {
        _ = session?.request([.string("rowMoves"), .int((rowRules.fades ? 1 : 0) | (rowRules.suppressesMotion ? 2 : 0) | (rowRules.isRigid ? 4 : 0)), rowRules.backdrop.map { .string($0) } ?? .null])
        if rowRules.fades { _ = tick() }
    }

    func pinRows(_ instance: Int) -> (LoomPinRows, [CGFloat])? {
        if let pinTable, pinTable.scroll == instance { return pinTable.table }
        guard var data = observe([.string("pinRows"), .int(instance), .double(now)]), let way = data.items(minimum: 8, { $0.double().map { CGFloat($0) } }), let rows = LoomPinRows(data) else { return nil }
        pinTable = (instance, (rows, way))
        return (rows, way)
    }

    func pinEntries() -> [LoomRowPinEntry]? {
        if let pinEntriesRead { return pinEntriesRead }
        guard var reader = observe([.string("pinEntries")]), let count = reader.count() else { return nil }
        var entries: [LoomRowPinEntry] = [], next: [UInt64: Element] = [:]
        for _ in 0..<count {
            guard let id = reader.integer(8), let node = reader.integer(4), reader.integer(4) != nil, let frame = reader.rect(), let raw = reader.value() else { return nil }
            guard let spec = LoomRowPinSpec(raw) else { continue }
            let element = Element.pinned(pins[id], node: Int32(truncatingIfNeeded: node), spec: raw, frame: frame)
            next[id] = element
            entries.append((element, spec, 0))
        }
        (pins, pinEntriesRead) = (next, entries)
        return entries
    }

    func slidePins(_ command: [Value], _ state: LoomRowPinState) -> Bool { !pins.isEmpty && state.present(observe(command), pins: pins) != nil && tick() }

    func placePins(_ state: LoomRowPinState, scale: CGFloat, _ shift: (Element) -> CGFloat?) -> Bool {
        pins.isEmpty || slidePins(state.projection(pins, scale: scale, shift: shift), state)
    }

    private func path(_ element: Element) -> [Value]? { var known: [ObjectIdentifier: [Value]] = [:]; return runtime?.pagePath(to: element, &known) }

    private func give(_ name: String, asList: Bool = true, again: Bool = false, slots: [ObjectIdentifier: [Value]] = [:], _ values: ((Element) -> [Value]?) -> [Value]) -> Bool {
        var known = slots
        let new = values { runtime?.pagePath(to: $0, &known) }
        guard new != given[name, default: []] || again && !new.isEmpty else { return true }
        given[name] = new
        return observe([.string(name)] + (asList ? [.list(new)] : new)) != nil && tick()
    }

    func mark(_ selection: TextSelection?, _ ink: (Element) -> Ink) -> Bool {
        give("markText", asList: false) { way in
            guard let selection, !selection.range.isEmpty, let e = selection.element, let way = way(e) else { return [] }
            return [.list(way), .int(selection.range.lowerBound), .int(selection.range.upperBound), .int(Int(ink(e).packed))]
        }
    }

    func focus(_ element: Element?) {
        let way = element.flatMap(path)
        guard element == nil || way != nil else { return }
        _ = send([[.int(26), way.map(Value.list) ?? .null]], at: .zero, modifiers: 0)
    }

    func side(of toggle: Element, turnedTo side: Bool?) -> Bool? { var answer = path(toggle).flatMap { observe([.string("switchSide"), .list($0), side.map(Value.bool) ?? .null]) }; return answer?.byte().map { $0 == 1 } }

    func movingParts(_ parts: [Element]) -> Set<ObjectIdentifier> {
        var known: [ObjectIdentifier: [Value]] = [:]
        let asked = parts.compactMap { part in runtime?.pagePath(to: part, &known).map { (ObjectIdentifier(part), Value.list($0)) } }
        guard !asked.isEmpty, var reply = observe([.string("movingParts"), .list(asked.map { $0.1 })]) else { return [] }
        var moving = Set<ObjectIdentifier>()
        for (id, _) in asked where reply.byte() == 1 { moving.insert(id) }
        return moving
    }

    func slide(_ row: Element, by offset: CGPoint?, fades: Bool, from height: CGFloat?, duration: Double, curve: String, at start: Double) {
        let offset = offset.map { Value.list([.double(Double($0.x)), .double(Double($0.y))]) } ?? .null
        slides.append((row.link, [offset, .int(fades ? 1 : 0), height.map { .double(Double($0)) } ?? .null, .double(start), .double(duration), .string(curve)]))
    }

    func followPage(_ screen: Screen) -> Bool {
        let paths = screen.scrollPathPage() === screen ? nil : screen.painter.scrollPaths
        paths?.follow(screen)
        let offset = paths.map(\.offset)
        guard offset != followed else { return true }
        (followed, slotsMoved) = (offset, true)
        return observe([.string("scrollPathPage")] + (offset.map { [$0.map(Value.double) ?? .null] } ?? [])) != nil && tick()
    }

    func startSlides() -> Bool {
        guard !slides.isEmpty else { return true }
        var known: [ObjectIdentifier: [Value]] = [:]
        let new = slides.compactMap { slide in slide.row.element.flatMap { runtime?.pagePath(to: $0, &known) }.map { Value.list([.list($0)] + slide.move) } }
        slides = []
        return new.isEmpty || observe([.string("slideRows"), .list(new)]) != nil && tick()
    }

    func giveDrafts(of screen: Screen) -> Bool {
        give("drafts") { way in
            var new = screen.painter.texts.drafts(in: screen, way)
            if let e = screen.painter.field?.element, e.kind == .codeField, !Field.secret(e), !sequence(first: e, next: \.parent).contains(where: { $0.style.preventsCapture }), let path = way(e) {
                new.append(.list([.list(path), .list(screen.painter.digits(e).entry.digits.map { $0.map(Value.int) ?? .null })]))
            }
            return new
        }
    }

    func giveLayers(of screen: Screen) -> Bool {
        var slots: [ObjectIdentifier: [Value]] = [:]
        if !screen.painter.layers.isEmpty, let handle { screen.hostingView?.media(on: handle) { slots[ObjectIdentifier($1)] = [.int(Int(truncatingIfNeeded: $0))] } }
        return give("hostLayers", slots: slots) { way in
            screen.painter.layers.values.compactMap { e, parts, isSeen in
                guard let e, !parts.isEmpty || !isSeen, !parts.contains(where: { $0.document != nil }), screen.painter.artworks[Painter.source(e)] == nil, let way = way(e) else { return nil }
                return .list([.list(way), .list(parts.contains { $0.dust != nil } ? [] : parts.map(\.told))])
            }
        }
    }

    func uncover(_ spoilers: Spoilers) -> Bool {
        let texts = spoilers.uncovered()
        guard !texts.isEmpty, hasStepped || texts.contains(where: { uncovered[ObjectIdentifier($0.element)] != $0.since }) else { return true }
        var known: [ObjectIdentifier: [Value]] = [:]
        let asked = texts.compactMap { text in runtime?.pagePath(to: text.element, &known).map { (text, $0) } }
        guard var held = observe([.string("uncover"), .list(asked.map { text, way in
            .list([.list(way), uncovered[ObjectIdentifier(text.element)] == text.since ? .null : .double(text.since)])
        })]) else { return false }
        (uncovered, hasStepped) = ([:], false)
        for (text, _) in asked {
            if held.byte() == 1 { uncovered[ObjectIdentifier(text.element)] = text.since } else { spoilers.forget(text.element) }
        }
        return tick()
    }

    func giveRaised(of screen: Screen) -> Bool {
        var ways: [ObjectIdentifier: [Value]] = [:], scrolls: [ObjectIdentifier: Set<Value>] = [:]
        let painter = screen.painter
        func raise(_ e: Element) {
            guard case let .scroll(scroll)? = painter.plane(of: e), let way = runtime?.pagePath(to: e, &ways) else { return }
            scrolls[scroll, default: []].insert(.list(way))
        }
        if painter.scrollPlanes.contains(where: { $0 != .view }) {
            painter.overMedia.values.forEach(raise)
            if screen.document.uses(.aboveNatives) { screen.runtime.root.forEachDescendant { if $0.style.aboveNatives { raise($0) } } }
        }
        let presented = painter.presentedElements?().compactMap { runtime?.pagePath(to: $0, &ways) } ?? []
        if !presented.isEmpty { scrolls[ObjectIdentifier(painter)] = Set(presented.map { .list($0) }) }
        raisedScrolls = scrolls.keys.sorted { UInt(bitPattern: $0) < UInt(bitPattern: $1) }
        let new = raisedScrolls.map { scrolls[$0] ?? [] }
        guard new != raised else { return true }
        raised = new
        return observe([.string("raiseInScrolls"), .list(new.map { .list(Array($0)) })]) != nil && tick()
    }

    func giveFound(of screen: Screen) -> Bool {
        let turned = hasTurned
        if turned { hasTurned = false; screen.rowsChanged?() }
        if !screen.painter.found.isEmpty, screen.runtime.hasPendingChanges { _ = screen.runtime.flush() }
        return give("found", again: turned) { way in
            screen.painter.found.values.joined().compactMap { mark in
                guard let e = mark.element, mark.text == e.textRuns, let way = way(e) else { return nil }
                return .list([.list(way), mark.ink.told, .list(mark.rects.flatMap(\.told))])
            }
        }
    }

    func land(_ e: Element) { landing.append(e.link) }

    func skipNextEntrances() { skipsEntrances = true }

    func placement(of element: Element) -> BodyPlacement? {
        guard !element.style.body.isNull, let way = path(element), var r = observe([.string("bodyPose"), .list(way)]),
              let x = r.double(), let y = r.double(), let cos = r.double(), let sin = r.double() else { return nil }
        return BodyPlacement(shift: CGPoint(x: x, y: y), cos: cos, sin: sin)
    }
    func hides(_ element: Element) -> Bool {
        !element.style.body.isNull && path(element).flatMap { observe([.string("bodyHidden"), .list($0)]) }?.firstFlag == true
    }
    func chains(in container: Element) -> [BodyChain] { [] }
    func softBodies(in container: Element) -> [SoftBody] { [] }
    func softBody(of element: Element) -> SoftBody? { nil }
    func camera(of container: Element) -> Affine? {
        guard !container.style.physics.isNull, let way = path(container), var r = observe([.string("bodyCamera"), .list(way)]),
              let x = r.double(), let y = r.double(), let zoom = r.double() else { return nil }
        return Affine(a: zoom, d: zoom, tx: x, ty: y)
    }

    func physicsPointer(_ phase: Int, _ p: CGPoint, scene: Element? = nil) -> Bool {
        var command: [Value] = [.string("physicsPointer"), .int(phase), .double(p.x), .double(p.y)]
        if let scene { guard let way = path(scene) else { return false }; command.append(.list(way)) }
        guard var r = observe(command), let event = r.text(), let args = r.values() else { return false }
        if !event.isEmpty { _ = runtime?.handle(event, args) }
        isMoving = true
        return true
    }

    func shownOpacity(of e: Element, indicator: Bool = false) -> Double? {
        var answer = path(e).flatMap { observe(indicator ? [.string("shownIndicator"), .list($0)] : [.string("shownOpacity"), .list($0), .double(clock.now)]) }
        return answer?.double()
    }

    func shownShaderFrames(of e: Element) -> Int {
        var answer = path(e).flatMap { observe([.string("shownShaderFrames"), .list($0)]) }
        return Int(clamping: answer?.integer(8) ?? 0)
    }

    func segmentFrames(of e: Element) -> [CGRect] {
        guard let path = path(e), var reply = observe([.string("segmentSlots"), .list(path)]) else { return [] }
        return reply.items(minimum: 32) { $0.rect() } ?? []
    }

    func scrollsTitles(_ e: Element) -> Bool {
        guard let path = path(e) else { return false }
        return observe([.string("scrollsTitles"), .list(path)])?.firstFlag == true
    }

    func search(in e: Element) -> (id: Int, state: LoomSurfaceSearch)? {
        guard let path = path(e), var reply = observe([.string("searchState"), .list(path)]),
              let id = reply.integer(8), let text = reply.text(), let open = reply.byte(), let responder = reply.byte() else { return nil }
        return (Int(truncatingIfNeeded: id), LoomSurfaceSearch(text, isOpen: open != 0, isResponder: responder != 0))
    }

    func writeSearch(_ text: String, to id: Int) {
        guard let handle else { return }
        let editor = Value.list([.int(Int(truncatingIfNeeded: handle)), .int(id)])
        _ = session?.accept([.string("writeField"), editor, .string(text)])
    }

    func tokenRect(_ e: Element, token id: Int64) -> CGRect? {
        guard let path = path(e), let id = Int(exactly: id) else { return nil }
        let removed = (e.textLayout as? TokenList)?.removedIndices(in: e) ?? []
        var reply = observe([.string("tokenRect"), .list(path), .int(id), .list(removed.map(Value.int))])
        return reply?.rect()
    }

    func hold(_ e: Element?) { holds.append((e?.link, clock.now)) }

    func giveHolds() -> Bool {
        guard !holds.isEmpty else { return true }
        var known: [ObjectIdentifier: [Value]] = [:]
        let asked = holds; holds = []
        for hold in asked {
            let way = hold.element?.element.flatMap { self.runtime?.pagePath(to: $0, &known) }
            guard observe([.string("hold"), way.map { .list($0) } ?? .null, .double(hold.at)]) != nil else { return false }
        }
        return tick()
    }

    func conceal(in screen: Screen, flights: Flights?, onLaunch: Bool = false) -> Bool {
        let elements = screen.painter.concealedElements + (flights?.concealed.filter(screen.isShown) ?? []), lifting = flights?.airborne(in: screen) ?? []
        var known: [ObjectIdentifier: [Value]] = [:]
        func path(_ e: Element) -> Value? { runtime?.pagePath(to: e, &known).map(Value.list) }
        let covers = flights?.covers(screen, path: path) ?? [], slide = lifting.isEmpty ? CGPoint.zero : screen.totalSlide
        let flying = !lifting.isEmpty || !covers.isEmpty
        guard flying || hasAirborne || concealsAgain && !elements.isEmpty || !concealed.elementsEqual(elements, by: { $0.element === $1 }) else { return true }
        guard var answer = observe([.string("conceal"), .list(elements.compactMap(path)), .list(lifting.compactMap(path)), .double(slide.x), .double(slide.y), .list(covers)]), let changes = answer.byte() else { return false }
        (concealed, hasAirborne, concealsAgain) = (elements.map(\.link), flying, false)
        if onLaunch && changes != 0 { session?.dirty = true; return true }
        return changes == 0 || tick()
    }

    func followHost(_ pulses: Pulses) -> Bool {
        skipsEntrances = false
        let running = pulses.running, new = running.filter { pulse in !pulsed.contains { $0.row === pulse.row && $0.start == pulse.start } }
        pulsed = running
        guard !landing.isEmpty || !new.isEmpty else { return true }
        var known: [ObjectIdentifier: [Value]] = [:]
        let ways = landing.compactMap { $0.element.flatMap { runtime?.pagePath(to: $0, &known) }.map(Value.list) }
        landing = []
        if !ways.isEmpty, observe([.string("landMotions"), .list(ways)]) == nil { return false }
        let signs = new.compactMap { pulse in pulse.row.element.map { Value.list([.int(0), .string($0.style.id), .double(pulse.start)]) } }
        return signs.isEmpty ? tick() : pointOut(signs)
    }

    func pointOut(_ signs: [Value]) -> Bool {
        let packet = LoomRustPacket(.list(signs)).bytes
        return page?.use { loom_page_point_out($0, packet, packet.count) }.state == LOOM_BRIDGE_DONE && tick()
    }

    func revealFocus(_ element: Element) {
        if let path = path(element) { _ = send([[.int(19), .list(path)]], at: .zero, modifiers: 0) }
    }

    private weak var glassPage: LoomBridgeObject?
    private var forwardedGlass: [ObjectIdentifier: Value] = [:]

    func giveGlassPresses(of screen: Screen) -> Bool {
        let painter = screen.painter
        guard !painter.externalGlassPresses.isEmpty || !forwardedGlass.isEmpty else { return true }
        if painter.prepareExternalGlassPresses(in: screen.runtime.root, forwardedOnly: true) { screen.redraw() }
        var known: [ObjectIdentifier: [Value]] = [:]
        // The app can press the pane and a separate icon together. Direct presses and tabs already move in Rust.
        let poses = painter.externalGlassPresses.compactMapValues { press -> Value? in
            guard press.forwarded, let element = press.element else { return nil }
            let pose = painter.shownGlassPress(press)
            guard !pose.isIdentity, let path = screen.runtime.pagePath(to: element, &known) else { return nil }
            return .list([.list(path), .double(Double(pose.m11)), .double(Double(pose.m22)), .double(Double(pose.m41)), .double(Double(pose.m42))])
        }
        guard poses != forwardedGlass || (!poses.isEmpty && glassPage !== page) else { return true }
        guard observe([.string("glassPresses"), .list(Array(poses.values))]) != nil else { return false }
        glassPage = page
        forwardedGlass = poses
        return tick()
    }

    func ghost(of row: Element) -> RowGhost? {
        guard let way = path(row), var reader = observe([.string("watchRow"), .list(way)]), let id = reader.integer(8) else { return nil }
        session?.beforeRowChange = { [weak self, weak session] in
            session?.beforeRowChange = nil
            guard let self, self.session === session, let page, let surface, tick() else { return }
            loom_host_page_begin()
            _ = loom_host_page_draw(page.id, Float(surface.size.width), Float(surface.size.height), Float(surface.scale))
        }
        return RowGhost(Int(bitPattern: UInt(id)), self)
    }

    func fade(_ ghost: RowGhost, as id: AnyHashable, at place: CGPoint, duration: Double, start: Double) {
        session?.beforeRowChange?()
        ghost.page = nil
        ghosts = ghosts.filter { $0.value.until > start }
        ghosts[id] = (ghost.id, start + duration)
        deadline = -.infinity
        _ = observe([.string("fadeRow"), .int(ghost.id), .double(Double(place.x)), .double(Double(place.y)), .double(start), .double(duration)])
    }

    func removeGhosts(_ ids: Set<AnyHashable>) { drop(ids.compactMap { ghosts.removeValue(forKey: $0)?.row }) }

    private func drop(_ rows: [Int]) {
        if !rows.isEmpty { _ = observe([.string("dropRows"), .list(rows.map { .int($0) })]) }
    }

    fileprivate func tick() -> Bool {
        let packet = Array("LPI0".utf8) + (0..<8).map { UInt8(truncatingIfNeeded: now.bitPattern >> (8 * $0)) }
        return page?.use { loom_page_advance($0, packet, packet.count) }.state == LOOM_BRIDGE_DONE && readMotion()
    }

    func fingerReach(at p: CGPoint, isInScroll: Bool) -> LoomFingerReach? {
        var reply = observe([.string("finger"), .double(Double(p.x)), .double(Double(p.y)), .bool(isInScroll)])
        return reply?.byte().flatMap(LoomFingerReach.init(rawValue:))
    }

    func turnScrollBar(_ id: UInt64, to target: Value) -> Bool {
        settle() && observe([.string("turnScrollBar"), .int(Int(truncatingIfNeeded: id)), target, .double(now)]) != nil && readMotion(turnedAt: now)
    }

    private var spokenStep: (read: UInt64, reached: UInt64) = (0, 0)

    func performAccess(_ page: UInt64, _ revision: UInt64, _ part: UInt32, _ args: [Value], open: (String) -> Void) -> Bool {
        let current = spokenStep.read == revision ? spokenStep.reached : revision
        var link: String?
        guard session?.access(page, revision: current, part: part, command: 14, arguments: args + [.double(now)], reply: { link = $0.text() }) == true else { return false }
        _ = readMotion(turnedAt: now)
        if var answer = observe([.string("revision")]), let reached = answer.integer(8) { spokenStep = (revision, reached) }
        if let link, !link.isEmpty { open(link) }
        return true
    }

    func observe(_ command: [Value]) -> LoomRustReader? { session?.request(command, observing: true) }

    private func turnsItself(_ pager: Element) -> Bool { pager.isPager && (heldPagers[ObjectIdentifier(pager)] == true || pager.pagerOffset == 0 && pager.revealAnimationFrom.isNaN) }

    func holdPager(_ pager: Element, at x: CGFloat) {
        heldPagers[ObjectIdentifier(pager)] = nil
        guard x == pager.pagerRest, let index = handles([pager]).first?.index else { return }
        if observe([.string("restPager"), .int(index)]) != nil { _ = tick() }
    }

    func syncPagers(_ runtime: LoomRustSession) -> Bool {
        guard pagerStepped || !heldPagers.isEmpty else { return false }
        pagerStepped = false
        var moved = false
        for (pager, place) in places(runtime) where pager.isPager {
            let id = ObjectIdentifier(pager)
            guard pager.pagerKeep >= 0 || pager.pagerOffset != 0 || !pager.revealAnimationFrom.isNaN || place.offset.x != pager.scrollOffset.x || heldPagers[id] != nil else { continue }
            let before = (pager.scrollOffset.x, pager.pagerKeep)
            guard var state = observe([.string("pagerState"), .int(place.instance)]), state.count() == pager.pageCount, let selected = state.count(), let kept = state.count() else { continue }
            pager.adoptPager(selected: selected - 1, keeping: kept - 1)
            let x = state.double().map { CGFloat($0) }
            let next = pager.clampedScrollOffset(x ?? place.offset.x)
            (pager.scrollOffset.x, pager.pagerOffset, pager.revealAnimationFrom) = (next, pager.pagerOffset(showing: next), .nan)
            heldPagers[id] = x != nil ? true : pager.pagerKeep >= 0 ? false : nil
            moved = moved || before != (next, pager.pagerKeep)
        }
        return moved
    }

    @discardableResult
    func readMotion(turnedAt time: Double? = nil) -> Bool {
        (lastScroll, glideOwner) = (nil, nil)
        guard let page, let bytes = try? page.use({ loom_page_motion($0) }).bytes(), let motion = LoomRustScroll.readHostMotion(bytes) else { return false }
        pagerStepped = true
        let moved = time == nil ? nil : zip(scrolls, motion.scrolls).first { $0.instance == $1.instance && $0.node == $1.node && $0.offset.y != $1.offset.y }
        if hasRow, motion.flags & 32 == 0, let runtime {
            _ = session?.adoptFrames(runtime)
            (runtime.delegate as? Screen)?.hostingView?.hostIsBehind = true
        }
        (hasRow, clearsTokens) = (motion.flags & 32 != 0, motion.flags & 64 != 0)
        if runtime?.pageSession != nil, runtime?.document.meta["tabGroup"] != nil, var reply = observe([.string("tabState")]), let tab = reply.byte() {
            (hasTab, holdsTab) = (tab & 1 != 0, tab & 2 != 0)
        }
        if scrolls.map(\.offset) != motion.scrolls.map(\.offset) { (scrollGeneration, hasTurned, listsMoved, slotsMoved, concealsAgain) = (scrollGeneration &+ 1, true, true, true, true) }
        (isMoving, isSwiping, needsHostTexts, deadline, scrolls) = (motion.flags & 1 != 0, motion.flags & 8 != 0, motion.needsHostTexts, motion.deadline, motion.scrolls)
        if let time, let runtime {
            turnedList = moved.flatMap { pair in places(runtime).first { $0.place.instance == pair.1.instance }?.place }
            if let e = turnedList?.element { (runtime.delegate as? Screen)?.painter.scrolled = (e, time) }
        }
        return true
    }
}

extension Screen {
    public func revealRow(_ id: String, scale: CGFloat, animated: Bool, flash: Bool) -> Bool {
        if hostedPage == nil, let view = hostingView, updateHostedPage(view.bounds.size, scale: scale, time: clock.now) != nil { return false }
        guard let page = hostedPage, page.settle(), var reply = page.observe([.string("revealRow"), .string(id), .double(scale), .bool(animated), .bool(flash)]),
              reply.byte() == 1, page.tick() else { return false }
        return runtime.pageSession?.adoptFrames(runtime) == true
    }

    func checkSpelling(_ page: RustHostedPage) {
        guard Self.speller != nil, let handle = page.handle else { return }
        let active = painter.field
        var known: [ObjectIdentifier: [Value]] = [:], changed = false
        for field in (active.map { [$0] } ?? []) + painter.leftFields {
            guard let e = field.element, fieldIsVisible(e), Field.checksSpelling(e), active === field || active?.element !== e else { continue }
            let layout = FieldLayout(e, type, field: field, texts: painter.texts)
            guard let checked = painter.checkSpelling(active === field ? field : nil, e, layout), checked.spelling.sent != handle, let way = runtime.pagePath(to: e, &known) else { continue }
            let marks = checked.spelling.marks.map { Value.list([.int($0.lowerBound), .int($0.upperBound)]) }
            let text = marks.isEmpty ? "" : checked.spelling.text
            if page.observe([.string("spelling"), .list(way), .string(text), .list(marks)]) != nil {
                (checked.spelling.sent, changed) = (handle, true)
            }
        }
        if changed { _ = page.tick() }
        if let active, active.edit.selection.isEmpty, painter.glass.keyWindow(),
           var reply = page.observe([.string("fieldWake"), .double(active.since)]), let delay = reply.double() { painter.again(delay) }
        if let wake = painter.wake { RenderWindows.current.wake(after: wake) }
    }

    var rustRowHole: Int? {
        guard rustHoldsRow, var row = hostedPage?.observe([.string("rowHole")]) else { return nil }
        return row.count()
    }

    func updateHostedPage(_ size: CGSize, scale: Double, time: Double) -> String? {
        let runtime = self.runtime
        #if !LOOM_NO_SWIFT_ENGINE
        if hostedPage == nil, document.uses(.physics), document.uses(.body, .joint, .game) { return "host physics bodies" }
        if painter.isStage { return "stage" }
        if reorder != nil, hostedPage?.hasRow != true || painter.art != nil && document.nodes.contains(where: { $0.kind == .image }) { return "rows are dragged" }
        if painter.swipes.tracks, hostedPage?.shows(runtime, theme, themeIdentity) != true { return "scrolling" }
        if !scrollActions.isIdle && !runtime.hasGeometryBindings || wheelRoll != nil || hostedPage == nil && (elasticEdge != nil || painter.scrolled.map { indicator($0.element) > 0 } == true) { return "scrolling" }
        if !slides.isEmpty || hostedPage == nil && painter.strips.contains(where: { $0.element?.revealAnimationFrom.isNaN == false }) { return "pages turn" }
        if !nested.isEmpty { return "child page" }
        if runtime.pageResourceLists == nil { return "prepared rows" }
        if embedded != nil || !inLayers.isEmpty || painter.art != nil, document.nodes.contains(where: { $0.kind == .media }) { return "embedded media" }
        if painter.menu != nil || painter.field != nil || painter.timeEntry != nil { return "open menu or field" }
        if focused != nil, document.uses(.aboveNatives) { return "keyboard focus over raised views" }
        if !painter.lights.isEmpty { return "lit row" }
        if !overlayEffects.isIdle { return "an effect plays" }
        #endif
        let pictures = painter.layers.values.compactMap { e, parts, _ in e.map { (source: Painter.source($0), id: LayerPart.picture(of: parts, filling: $0.frame.size)) } }
        painter.artworks = Dictionary(grouping: pictures, by: \.source).compactMapValues { same in Set(same.map(\.id)).count == 1 ? same[0].id : nil }
        takeUpdates(in: size)
        if runtime.pageSession != nil, !scrollActions.isIdle {
            hostedPage?.isAwake = true
            guard hostedPage?.settle() != false else { return "pending scroll" }
            _ = scrollActions.update(self, session: session, time: time)
        }
        (session.engine.scale, session.engine.interfaceScale) = (CGFloat(scale), RenderWindows.current.interfaceScale)
        painter.scale = CGFloat(scale)
        let held = hostedPage ?? RustHostedPage(clock, painter.swipes)
        if let stable = held.stableArtworks(painter.artworks) { painter.artworks = stable }
        if runtime.hasGeometryBindings, session.awaitsRows { session.buildMoreRows() }
        hostedPage = held
        if !RustHostedPage.rustOnly, painter.field != nil || painter.timeEntry != nil { return "open menu or field" }
        held.rowRules = .init(fades: session.hostRules.fadesOffscreenMoves, suppressesMotion: session.hostRules.suppressesRowMotion, isRigid: session.hostRules.rigidRows, backdrop: session.hostRules.moveBackdrop)
        let flags = rustFlags | LoomView.buttonFeedbackFlags | 4096 | (parent?.painter.isStage == true && hostingView?.masksToBounds == false ? 524288 : 0) | (document.meta["tabGroup"] == nil ? 0 : (painter.glass.enabled && TabGroup.lensEnabled() ? 0 : 2048) | (stillsTabs == reducesMotion ? 0 : 131072)) | 16 | (painter.glass.keyWindow() ? 0 : 64) | (painter.isActive() ? 512 : 0) | (painter.nativeControls.contains(.textField) ? 128 : 0)
        let insets = hostingView?.hostScrollInsets ?? fittedList.map { (top: $0.contentInsetTop, bottom: $0.contentInsetBottom) }
        let step = { held.update(runtime, palette: self.theme, theme: self.themeIdentity, type: self.type, names: self.hostingView?.registeredTextNames, hostText: { self.rustHostText($0) }, size: size, scale: scale, time: time, flags: flags, insets: insets, pause: self.hostLoopPause, layout: { self.relayout() }) }
        func failure(_ operation: String) -> String { "prepare surface \(operation) \(runtime.pageSession?.failure as? LoomPageFailure ?? .unavailable)" }
        guard step() else { return failure("render") }
        guard held.giveGradientSpaces() else { return failure("gradient spaces") }
        session.engine.hostedSession = held.session
        held.retireArtworkSlots()
        if held.clearsTokens {
            held.wake { relayout() }
            type.grown += held.takeCalls("cleared").map { ($0.0, true, $0.0.scrollOffset.y) }
            _ = clearQueries()
        }
        if runtime.hasLoadMore, var more = held.observe([.string("loadMore")]) {
            while let id = more.text() { _ = runtime.handle("loadMore", [.string(id)]) }
        }
        #if !LOOM_NO_SWIFT_ENGINE
        if probe != nil || runtime.dropTargets || scenes != nil || physicsSimulation != nil, var frames = held.observe([.string("openingFrames")]) { _ = runtime.root.adoptPageFrames(&frames) }
        physicsSimulation?.sync()
        #endif
        if !painter.swipes.isEmpty || held.isSwiping {
            held.followSwipes { held.wake { relayout() } }
            if held.holdsSwipes { _ = held.settle() }
            painter.swipes.playIcons()
        }
        guard held.followPage(self) else { return failure("scroll path of another page") }
        painter.rowMoves.removeSettled(at: time)
        guard held.giveLayers(of: self), held.startSlides(), held.giveDrafts(of: self), held.giveFound(of: self), held.giveRaised(of: self),
              held.uncover(type.spoilers) else { return failure("rows") }
        held.session?.retirePageRows()
        if let pins = painter.rowPins, !pins.update(self, on: held, again: step) { return failure("pinned views") }
        guard held.conceal(in: self, flights: painter.flights), held.giveHolds() else { return failure("views that the app hides or holds") }
        painter.pulses.removeSettled(at: time)
        guard held.followHost(painter.pulses), held.giveGlassPresses(of: self) else { return failure("effects") }
        guard held.mark(painter.selection, painter.selectionInk(of:)) else { return failure("marked text") }
        guard held.giveHostTexts(rustHostText) else { return failure("host text layouts") }
        if runtime.pageSession == nil, wantedFocus != nil, hasKeyboard(), !Self.rustKeys { return "keyboard focus" }
        return nil
    }

    private func rustHostText(_ name: String) -> HostedText? {
        if let held = hostedPage { hostingView?.attachHostText(name, to: held) }
        return type.hostedText?(LoomHostText.spans(id: name, generation: 0, text: ""))
    }

    func inputRustPage(_ handle: UInt64, _ size: CGSize, scale: Double, at p: CGPoint, events: [[Value]]) -> (consumed: Bool, moved: Bool) {
        let known = hostedPage?.surface
        let surface = RustHostedPage.Surface(size: size, scale: scale, flags: known?.flags ?? rustFlags, resources: known?.resources ?? 0, below: known?.below ?? 0, fields: known?.fields ?? [], indicator: known?.indicator, spoken: known?.spoken).values(rustPageNow)
        let report = hostedPage?.session != nil && (document.uses(.vertical) || runtime.hasGeometryBindings || hostedPage?.usesSwipes == true)
        let at: [Value] = [.double(Double(p.x)), .double(Double(p.y)), .int(Int(scrollModifiers))] + (report ? [.bool(true)] : [])
        let packet = LoomRustPacket(.list([.list(surface), .list([]), .list(at), .list(events.map { .list($0) })])).bytes
        guard var data = try? loom_page_input(handle, packet, packet.count).bytes(), !report || hostedPage?.session?.acceptInput(&data, events: events) == true, data.count >= 9 else { return (false, false) }
        hostedPage?.readMotion(turnedAt: clock.now)
        if hostedPage?.needsHostTexts == true { _ = hostedPage?.giveHostTexts(rustHostText) }
        let looks = (0..<4).reduce(0) { $0 | Int(data[5 + $1]) << (8 * $1) }
        return (data[4] != 0, data.count > 9 + 5 * looks)
    }

    var rustFlags: Int { (theme.isDark ? 1 : 0) | (rightToLeft ? 2 : 0) | (reducesMotion ? 4 : 0) | (GlassSetting.reducesTransparency ? 32 : 0) | (GlassSetting.blurs ? 0 : 65536) | (painter.isFixture ? 256 : 0) | (GlassHost.capturing ? 262144 : 0) }

    func wheelRustPage(_ handle: UInt64, _ size: CGSize, scale: Double, at p: CGPoint, dx: Double, dy: Double, precise: Bool, phase: Int, momentum: Int, velocity: CGPoint = .zero) -> (consumed: Bool, moved: Bool) {
        let line = precise ? 1 : Self.wheelLineHeight
        let wheel: [Value] = [.int(3), .double(Double(p.x)), .double(Double(p.y)), .double(dx / line), .double(dy / line), .int(phase), .int(momentum), .bool(precise), .int(Int(scrollModifiers)), .bool(painter.swipes.isInverted())]
        var events: [[Value]] = [[.int(9), .bool(Self.rollsWheel), .bool(parent != nil && hostingView == nil)], wheel]
        if velocity != .zero { events.insert([.int(22), .double(Double(velocity.x)), .double(Double(velocity.y))], at: 1) }
        events.insert([.int(23), .bool(hostBounces)], at: 1)
        events.insert([.int(24), .bool(Self.endsScrollAtRest)], at: 1)
        if hostedPage?.usesSwipes == true {
            let refused = painter.swipes.refusals(dx: dx, dy: dy, precise: precise)
            events.insert([.int(13), .bool(refused.late), .bool(refused.trailing), .bool(refused.leading)], at: 1)
        }
        return inputRustPage(handle, size, scale: scale, at: p, events: events)
    }
}
#endif
