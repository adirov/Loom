#if LOOM_PORTABLE && !os(Android)
import CLoomBridge
import CLoomHost
import Foundation
import LoomBridge
import LoomCore
@_spi(LoomDesktop) import LoomUI

final class RustHostedPage {
    static let rustOnly = LoomSwiftTrial.rustOnly
    static var isOn = ProcessInfo.processInfo.environment["TG_RUST_UI_PAGES"] != "0"
    private struct Opening: Equatable { let runtime: ObjectIdentifier, theme: Int, isDark: Bool, locale: String, trust: LoomTrust }
    struct Surface: Equatable { let size: CGSize, scale: Double, flags: Int, resources: Int, fields: [Value] }
    struct RowRules: Equatable { var fades = false, backdrop: String? }
    private(set) var now = 0.0
    private(set) var hasRow = false
    private let swipes: RowSwipes
    private(set) var usesSwipes = false, holdsSwipes = true, isSwiping = false
    private var held: LoomRustSwipe.Held?, swiped: (id: Int, element: Weak)?
    private struct Weak { weak var element: Element? }
    var rowRules = RowRules() { didSet { if rowRules != oldValue { sendRowRules() } } }

    private let clock: Clock
    fileprivate var session: LoomRustSession?
    private var opening: Opening?, colors = Value.null, wallpaper: (mode: LoomWallpaperMode?, phase: Int) = (nil, 0)
    private struct ArtworkSlot {
        let id: UInt32
        var stamp: UInt32
        var width: UInt32
        var height: UInt32
        var seenAt: UInt
    }
    private var artworkSession = loom_image_session(), artworkSlots: [String: ArtworkSlot] = [:], artworkFrame: UInt = 0
    private var sentTextVersion: UInt64?
    private var page: LoomBridgeObject? { session?.handle }
    private var ringed: ElementLink?, knowsRing = true
    var revealsFocus = false
    private var landing: [ElementLink] = [], skipsEntrances = false, pulsed: [(row: ElementLink, start: Double)] = []
    private var concealed: [ElementLink] = [], concealsAgain = false, holds: [(element: ElementLink?, at: Double)] = []
    private var heldPagers: [ObjectIdentifier: Bool] = [:], pagerStepped = false
    private var pins: [UInt64: Element] = [:], pinShifts: [UInt64: CGFloat] = [:], pinEntriesRead: [LoomRowPinEntry]?
    final class RowGhost {
        fileprivate let id: Int
        fileprivate weak var page: RustHostedPage?
        fileprivate init(_ id: Int, _ page: RustHostedPage) { (self.id, self.page) = (id, page) }
        deinit { page?.drop([id]) }
    }
    private var slides: [(row: ElementLink, move: [Value])] = [], ghosts: [AnyHashable: (row: Int, until: Double)] = [:], fades: [(row: Int, command: [Value])] = [], recordsRows = false, hasTurned = false, drafts: [Value] = [], found: [Value] = [], followed: Double??
    private var uncovered: [ObjectIdentifier: Double] = [:], hasStepped = false
    private weak var runtime: LoomRuntime?
    private(set) var takesKeys = false, reason: String?, isMoving = false, clearsTokens = false, deadline = Double.infinity
    private(set) var scrolls: [LoomRustScroll] = [], surface: Surface?
    var isAwake = true
    private var rowsChanged = false, rowCounts: [ObjectIdentifier: Int] = [:], turned: (instance: Int, at: Double)?
    private(set) var pulled: [Element] = [], turnedList: (element: Element, at: Double)?
    private var marked: [Value]?
    private(set) var listsMoved = false
    var holdsLists: Bool { !isAwake && !scrolls.isEmpty }
    var isPulled: Bool { scrolls.contains { $0.isPulled } }
    var scrollOffset: CGPoint? { scrolls.first?.offset }

    var handle: UInt64? { page?.id }

    init(_ clock: Clock, _ swipes: RowSwipes) {
        (self.clock, self.swipes) = (clock, swipes)
        swipes.forgetRust()
    }

    deinit {
        session?.stopPageRows()
        runtime?.setRustSync(false)
        if artworkSession == loom_image_session() { artworkSlots.values.forEach { loom_image_close($0.id) } }
    }

    // Rust keeps the host picture handle in its image asset. Keep that handle stable
    // while the Swift layer replaces the source image for an animated artwork.
    func stableArtworks(_ raw: [String: UInt32]) -> [String: UInt32]? {
        artworkFrame &+= 1
        let session = loom_image_session()
        if artworkSession != session {
            artworkSession = session
            artworkSlots.removeAll()
        }
        var stable: [String: UInt32] = [:]
        for (name, source) in raw {
            let width = loom_image_width(source), height = loom_image_height(source), stamp = loom_image_stamp(source)
            guard width > 0, height > 0 else { return nil }
            if let slot = artworkSlots[name], slot.stamp == stamp, slot.width == width, slot.height == height {
                artworkSlots[name]?.seenAt = artworkFrame
                stable[name] = slot.id
                continue
            }
            let target = artworkSlots[name]?.id ?? loom_image_create()
            guard target > 0, Self.copy(source, to: target) else {
                if artworkSlots[name] == nil, target > 0 { loom_image_close(target) }
                return nil
            }
            artworkSlots[name] = ArtworkSlot(id: target, stamp: stamp, width: width, height: height, seenAt: artworkFrame)
            stable[name] = target
        }
        return stable
    }

    // Keep an artwork for two seconds after its last frame so an in-flight Rust
    // transition cannot observe a closed image. The page owns the remaining slots.
    func retireArtworkSlots() {
        let cutoff = artworkFrame > 120 ? artworkFrame - 120 : 0
        let stale = artworkSlots.filter { $0.value.seenAt <= cutoff }.map { $0.key }
        for name in stale {
            if let slot = artworkSlots.removeValue(forKey: name), artworkSession == loom_image_session() { loom_image_close(slot.id) }
        }
    }

    private static func copy(_ source: UInt32, to target: UInt32) -> Bool {
        let width = loom_image_width(source), height = loom_image_height(source), count = Int(width) * Int(height) * 4
        guard count > 0 else { return false }
        var pixels = [UInt8](repeating: 0, count: count)
        guard loom_image_copy(source, &pixels, count) else { return false }
        for i in stride(from: 0, to: count, by: 4) { pixels.swapAt(i, i + 2) }
        return loom_image_show(target, width, height, pixels, count)
    }

    static func wheelRefusal(_ document: Document) -> String? {
        if !loomRustControls, document.uses(.reveal, .onSwipe) { return "swipe actions" }
        if document.uses(.pager), document.uses(.reveal, .onSwipe) { return "swipe actions on pages that turn" }
        return nil
    }

    private static func takesKeys(_ runtime: LoomRuntime) -> Bool {
        guard runtime.document.nodes.contains(where: { [.textField, .timePicker, .keyEntry, .codeField].contains($0.kind) }),
              !["key", "fieldKey", "paste"].contains(where: runtime.hasHandler) else { return false }
        return runtime.document.nodes.allSatisfy { node in
            switch node.kind {
            case .textField: return !node.props.contains { [.onChange, .onTap, .onFocus, .secretField].contains($0.key) }
            case .codeField where node.props.contains { $0.key == .secretField }: return false
            case .timePicker, .keyEntry, .codeField: return runtime.document.slot(named: "$focusedField") == nil && (node.kind == .timePicker || !node.props.contains { $0.key == .onFocus })
            case .searchField, .tokenField: return false
            default: return !node.kind.isScroll || !holdsPicker(node, runtime.document.nodes)
            }
        }
    }

    private static func holdsPicker(_ node: Node, _ nodes: [Node]) -> Bool {
        node.children.contains { nodes.indices.contains(Int($0)) && ([.timePicker, .keyEntry, .codeField].contains(nodes[Int($0)].kind) || holdsPicker(nodes[Int($0)], nodes)) }
    }

    private static func opening(_ runtime: LoomRuntime, _ palette: Palette) -> Opening {
        Opening(runtime: ObjectIdentifier(runtime), theme: palette.identity, isDark: palette.isDark, locale: runtime.environment?.localized("Language.Name") ?? "", trust: runtime.trust)
    }

    func shows(_ runtime: LoomRuntime, _ palette: Palette) -> Bool { opening == Self.opening(runtime, palette) }

    func update(_ runtime: LoomRuntime, palette: Palette, type: Typesetter, names: (version: UInt64, list: Value)?, size: CGSize, scale: Double, time: Double, flags: Int, insets: (top: CGFloat, bottom: CGFloat)?, pause: Value = .null, layout: () -> Void) -> Bool {
        now = time
        let next = Self.opening(runtime, palette)
        let namesToSend = page == nil || next != opening || names?.version != sentTextVersion ? names?.list : nil
        sentTextVersion = names?.version
        let fields = Value.list([.double(Double(type.textFieldInset)), .bool(type.alignsTextFieldsByWritingDirection), .bool(type.secrets.isEmpty)])
        let nextSurface = Surface(size: size, scale: scale, flags: flags, resources: runtime.layoutRevision, fields: [
            insets.map { .double(Double($0.top)) } ?? .null, insets.map { .double(Double($0.bottom)) } ?? .null, .list([]), fields, pause
        ])
        if next != opening || page == nil {
            if page != nil {
                wake(layout)
                swipes.forgetRust()
                holdsSwipes = true
            }
            opening = next
            self.runtime = runtime
            return open(runtime, palette, type, nextSurface, namesToSend) && settle(restoring: true) && hang(palette)
        }
        guard page != nil, leaseRows(runtime), settle(nextSurface), hang(palette) else { return false }
        if runtime.pageSession == nil { runtime.deferFlushForRust() }
        let events = runtime.takeRustEvents()
        if namesToSend == nil, events.isEmpty, fades.isEmpty, runtime.pageSession == nil || session?.dirty == false, nextSurface == surface, !isMoving, deadline > time { return true }
        for fade in fades { _ = observe(fade.command) }
        fades = []
        return step(nextSurface, events, [], namesToSend) && hang(palette)
    }

    private func hang(_ palette: Palette) -> Bool {
        guard let surface, runtime?.document.uses(.gradient) == true, observe([.string("needsWallpaper")])?.firstFlag == true, palette.wallpaper() != wallpaper else { return true }
        wallpaper = palette.wallpaper()
        return session?.theme(colors, LoomWallpaperMode.packet(wallpaper)) == true && step(surface, [], [])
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

    var nextWake: Double? {
        var answer = observe([.string("nextWake")])
        return answer?.double()
    }

    typealias ParticleFrame = (id: UInt64, runs: Int, sources: Int, cells: [Int], sparks: [Spark])
    func particles(_ index: Int = 0) -> ParticleFrame? {
        guard var reply = observe([.string("particles"), .int(index)]), let id = reply.integer(8), let runs = reply.count(), let sources = reply.count() else { return nil }
        var cells: [Int] = [], sparks: [Spark] = []
        while !reply.isAtEnd {
            guard let cell = reply.double(), let x = reply.double(), let y = reply.double(), let scale = reply.double(), let turn = reply.double(),
                  let r = reply.double(), let g = reply.double(), let b = reply.double(), let a = reply.double() else { return nil }
            cells.append(Int(cell))
            sparks.append(Spark(x: x, y: y, scale: scale, turn: turn, ink: Ink(r, g, b, a)))
        }
        return (id, runs, sources, cells, sparks)
    }

    var hasLeavingViews: Bool { observe([.string("leaving")])?.firstFlag == true }

    func follow(_ runtime: LoomRuntime) {
        if hasRow { isAwake = false }
        runtime.deferFlushForRust()
        if let surface { _ = step(surface, runtime.takeRustEvents(), []) }
    }

    private func step(_ next: Surface, _ events: [Value], _ scrolls: [Value], _ names: Value? = nil) -> Bool {
        guard let page else { return false }
        if skipsEntrances, !events.isEmpty {
            skipsEntrances = false
            _ = observe([.string("skipEntrances")])
        }
        (surface, hasStepped) = (next, true)
        concealsAgain = true
        pinEntriesRead = nil
        if let session, runtime?.pageSession === session { return session.render(values(next, names), scrolls) && readMotion() }
        let packet = LoomRustPacket(.list([.list(values(next, names)), .list([]), .list(events), .list(scrolls)])).bytes
        reason = nil
        let answer = page.use { loom_page_advance($0, packet, packet.count) }
        guard answer.state == LOOM_BRIDGE_DONE else { reason = reason ?? "step refused"; return false }
        return readMotion(turnedAt: events.isEmpty && scrolls.isEmpty ? now : nil)
    }

    func sendMediaEvents() -> Bool {
        guard let page, let surface else { return false }
        var events: [Value] = []
        while true {
            let next = loom_host_page_take_media_event(page.id)
            let record: Value
            switch next.kind {
            case 1: record = LoomMediaPlaybackEvent.loaded(frames: Int(next.value))
            case 2: record = LoomMediaPlaybackEvent.reached(frame: Int(next.value))
            case 3: record = LoomMediaPlaybackEvent.looped(frame: Int(next.value))
            case 4: record = LoomMediaPlaybackEvent.ended(frame: Int(next.value))
            default:
                guard !events.isEmpty else { return false }
                return step(surface, events, [])
            }
            events.append(.list([.int(3), .int(Int(next.instance)), .int(36), .list([record])]))
        }
    }

    func send(_ events: [[Value]], at p: CGPoint, modifiers: UInt32) -> [UInt8]? {
        guard settle(), let page, let surface else { return nil }
        knowsRing = ringed == nil
        let at: [Value] = [.double(Double(p.x)), .double(Double(p.y)), .int(Int(modifiers))]
        let packet = LoomRustPacket(.list([.list(values(surface)), .list([]), .list(at), .list(events.map { .list($0) })])).bytes
        pinEntriesRead = nil
        guard let data = try? page.use({ loom_page_input($0, packet, packet.count) }).bytes() else { return nil }
        _ = readMotion()
        return data
    }

    func cursor(at p: CGPoint, pointsAtButtons: Bool) -> (kind: UInt32?, asksSwift: Bool)? {
        guard var shape = observe([.string("pointer"), .double(Double(p.x)), .double(Double(p.y)), .bool(pointsAtButtons)]),
              let asksSwift = shape.byte(), let kind = shape.integer(4) else { return nil }
        return (kind == UInt64(UInt32.max) ? nil : UInt32(kind), asksSwift == 1)
    }

    private func places(_ runtime: LoomRuntime) -> [(element: Element, place: LoomRustPlace)] {
        var known: [Int32: [Element]] = [:]
        runtime.root.forEachInSubtree { if $0.kind.isScroll || $0.kind == .tokenField { known[$0.node, default: []].append($0) } }
        return scrolls.compactMap { scroll in
            var same = known[scroll.node] ?? []
            if same.count > 1 || scrolls.contains(where: { $0.node == scroll.node && $0.instance != scroll.instance }) {
                same = handles(same).filter { $0.index == scroll.instance }.map(\.element)
            }
            return same.count == 1 ? (same[0], LoomRustPlace(same[0], scroll, lists: runtime.lazyForEaches)) : nil
        }
    }

    private func ask(_ request: [Value]) -> [Value]? {
        var reader = observe(request)
        return reader?.values()
    }

    private func handles(_ elements: [Element]) -> [(id: Int, index: Int, element: Element)] {
        var known: [ObjectIdentifier: [Value]] = [:]
        let paths = elements.compactMap { way(to: $0, &known).map(Value.list) }
        guard !paths.isEmpty, paths.count == elements.count, var reply = observe([.string("rowHandles"), .list(paths)]) else { return [] }
        return elements.compactMap { e in
            guard let id = reply.integer(8), let index = reply.count(), index != UInt32.max else { return nil }
            return (Int(truncatingIfNeeded: id), index, e)
        }
    }

    private func element(_ id: Int, _ node: Int32) -> Element? {
        var candidates: [Element] = []
        runtime?.root.forEachInSubtree { if $0.node == node { candidates.append($0) } }
        let matches = handles(candidates).filter { $0.id == id }
        guard matches.count == 1 else { return nil }
        swiped = (id, Weak(element: matches[0].element))
        return matches[0].element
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
        for call in read.calls {
            if swiped?.id != call.id || swiped?.element.element?.parent == nil { wake() }
            if let e = element(call.id, call.node) { swipes.answer(call, on: e) }
        }
    }

    func endSwipes() {
        if usesSwipes, let held, held.kind != .row, let e = element(held.id, held.node) { swipes.resume(held, on: e) }
        swipes.forgetRust()
    }

    private func giveSwipes() -> Bool {
        guard usesSwipes, holdsSwipes, let session else { return false }
        holdsSwipes = false
        let rows = swipes.given { handles([$0]).first?.id }
        guard isSwiping || !rows.isEmpty else { return false }
        return session.request([.string("swipes"), .list(rows.map(\.value))]) != nil
    }

    fileprivate func followRows(_ session: LoomLayoutSession, in size: CGSize) -> Bool {
        guard holdsLists, surface?.size == size, let runtime, !runtime.awaitsFlush,
              !runtime.hasBusy, !runtime.hasGeometryBindings, !runtime.document.uses(.onChangeOf, .sound, .audio),
              runtime.lazyForEaches.count == 1, let list = runtime.lazyForEaches.first else { return false }
        guard rowsChanged else { return true }
        let previous = list.children.compactMap { $0.locals.last }
        guard var changes = observe([.string("rowChanges"), .int(Int(list.node)), .int(list.rowCount), .list(previous)]),
              let leaving = changes.counts(), let arriving = changes.counts() else { return false }
        for index in leaving { runtime.unrealize(list, row: index) }
        for index in arriving where runtime.realize(list, row: index) == nil { return false }
        rowsChanged = false
        _ = session.runAppearanceHandlers()
        return true
    }

    func wake(includingSwipes: Bool = true, _ layout: () -> Void) {
        defer { if includingSwipes { takeSwipes() } }
        listsMoved = false
        runtime?.restoreDeferredFlush()
        let needsPlaces = holdsLists
        isAwake = true
        guard needsPlaces, let runtime else { return layout() }
        (pulled, turnedList) = ([], nil)
        var positions = places(runtime)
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
                    if let turned, turned.instance == place.instance { turnedList = (element, turned.at) }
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
        rowCounts = Dictionary(uniqueKeysWithValues: positions.map { (ObjectIdentifier($0.element), $0.place.count) })
    }

    func settle(_ next: Surface? = nil, restoring: Bool = false) -> Bool {
        if next == nil { now = (runtime?.delegate as? Screen)?.drawing == true ? clock.advanced : clock.now }
        var gave = giveSwipes()
        guard isAwake || gave else { return true }
        defer { (isAwake, rowCounts, revealsFocus) = (false, [:], false) }
        for _ in 0 ..< 4 {
            guard let surface = next ?? surface, let runtime, gave || !scrolls.isEmpty else { return true }
            let requests = !isAwake ? [] : places(runtime).compactMap { element, place in !turnsItself(element) && rowCounts[ObjectIdentifier(element)] ?? place.count == place.count ? place.request(deferred: false, holdsPull: true) : nil }
            if requests.isEmpty, !gave { return true }
            gave = false
            if revealsFocus || restoring { _ = observe([.string("revealFocus")]) }
            let edits = hasRow && !requests.isEmpty ? runtime.takeRustEvents() : []
            guard step(surface, edits, edits.isEmpty ? requests : []) else { return false }
        }
        return true
    }

    private func values(_ s: Surface, _ names: Value? = nil) -> [Value] {
        let grid = RenderWindows.current.grid(density: s.scale)
        return [.double(Double(s.size.width)), .double(Double(s.size.height)), .double(now), .double(Double(grid.factor)), .double(Double(grid.backing)), .int(s.flags), .null, .int(s.resources)] + s.fields + (names.map { [$0] } ?? [])
    }

    private func leaseRows(_ runtime: LoomRuntime) -> Bool { session?.leasePageRows(runtime.pageResourceLists ?? []) == true }
    func retireRows() { session?.retirePageRows() }

    private func open(_ runtime: LoomRuntime, _ palette: Palette, _ type: Typesetter, _ surface: Surface, _ names: Value?) -> Bool {
        session?.stopPageRows()
        (session, reason, self.surface, takesKeys) = (nil, nil, surface, Self.takesKeys(runtime))
        (pins, pinShifts, pinEntriesRead) = ([:], [:], nil)
        (slides, ghosts, fades, recordsRows, hasTurned, drafts, found, uncovered) = ([], [:], [], false, false, [], [], [:])
        (usesSwipes, isSwiping, held, swiped, followed) = (runtime.document.uses(.reveal, .onSwipe), false, nil, nil, nil)
        let glass = ["glassBase": nil, "glassBaseLight": "light", "glassBaseDark": "dark"].compactMapValues { palette.baseGlassTint($0) }
        (colors, wallpaper) = (.record(palette.colors.merging(glass) { $1 }.mapValues { ink in .list([ink.r, ink.g, ink.b, ink.a].map { .double(min(1, max(0, $0))) }) }), (nil, 0))
        (concealed, holds) = ([], [])
        (landing, skipsEntrances, pulsed) = ([], false, [])
        (heldPagers, pagerStepped) = ([:], true)
        (marked, ringed, knowsRing) = (nil, nil, true)
        #if LOOM_NO_SWIFT_ENGINE
        guard let active = runtime.pageSession, active.theme(colors, .null), active.render(values(surface, names), []) else { return false }
        session = active
        #else
        runtime.setRustSync(true)
        var settings = values(surface, names)
        settings[10] = runtime.leasedRows
        session = LoomRustSession(runtime, text: type, settings: .list(settings), colors: colors, drawsPins: true)
        #endif
        guard page != nil, leaseRows(runtime), !runtime.hasLazyRowResources || step(surface, [], []) else { reason = reason ?? "open refused"; return false }
        if rowRules != RowRules() { sendRowRules() }
        return readMotion()
    }

    private func sendRowRules() {
        _ = session?.request([.string("rowMoves"), .int(rowRules.fades ? 1 : 0), rowRules.backdrop.map { .string($0) } ?? .null])
        if rowRules.fades { _ = tick() }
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

    func placePins(_ shift: (Element) -> CGFloat?) -> Bool {
        let shifts = pins.compactMapValues(shift)
        guard shifts != pinShifts else { return true }
        let values = shifts.map { Value.list([.int(Int(bitPattern: UInt($0.key))), .double($0.value)]) }
        guard observe([.string("positionPins"), .list(values)]) != nil else { return false }
        pinShifts = shifts
        return tick()
    }

    private func way(to element: Element, _ known: inout [ObjectIdentifier: [Value]]) -> [Value]? {
        if let way = known[ObjectIdentifier(element)] { return way }
        guard let runtime else { return nil }
        let node = Value.int(Int(element.node)), way: [Value]
        if let parent = element.parent {
            guard let before = self.way(to: parent, &known) else { return nil }
            if parent.kind == .forEach { way = before + [node, .int(-1), element.key] }
            else { way = before + [node, .int(parent.children.prefix { $0 !== element }.filter { $0.node == element.node }.count), .null] }
        } else {
            guard element === runtime.root else { return nil }
            way = [node, .int(0), .null]
        }
        known[ObjectIdentifier(element)] = way
        return way
    }

    func mark(_ selection: TextSelection?, _ ink: (Element) -> Ink) -> Bool {
        var known: [ObjectIdentifier: [Value]] = [:]
        let next: [Value]? = selection.flatMap { selection in
            guard !selection.range.isEmpty, let e = selection.element, let way = way(to: e, &known) else { return nil }
            return [.list(way), .int(selection.range.lowerBound), .int(selection.range.upperBound), .int(Int(ink(e).packed))]
        }
        guard next != marked else { return true }
        guard observe([.string("markText")] + (next ?? [])) != nil else { return false }
        marked = next
        return tick()
    }

    func ring(_ e: Element?) -> Bool {
        guard !knowsRing || ringed?.element !== e else { return true }
        var known: [ObjectIdentifier: [Value]] = [:]
        let way = e.flatMap { self.way(to: $0, &known) }
        guard e == nil || way != nil, var answer = observe([.string("ring"), way.map { .list($0) } ?? .null]), let moved = answer.byte() else { return false }
        (ringed, knowsRing) = (e?.link, true)
        return moved == 0 || tick()
    }

    func slide(_ row: Element, by offset: CGPoint?, fades: Bool, from height: CGFloat?, duration: Double, curve: String, at start: Double) {
        let offset = offset.map { Value.list([.double(Double($0.x)), .double(Double($0.y))]) } ?? .null
        slides.append((row.link, [offset, .int(fades ? 1 : 0), height.map { .double(Double($0)) } ?? .null, .double(start), .double(duration), .string(curve)]))
    }

    func followPage(at offset: Double??) -> Bool {
        guard offset != followed else { return true }
        followed = offset
        return observe([.string("scrollPathPage")] + (offset.map { [$0.map(Value.double) ?? .null] } ?? [])) != nil && tick()
    }

    func startSlides() -> Bool {
        guard !slides.isEmpty else { return true }
        var known: [ObjectIdentifier: [Value]] = [:]
        let new = slides.compactMap { slide in slide.row.element.flatMap { way(to: $0, &known) }.map { Value.list([.list($0)] + slide.move) } }
        slides = []
        return new.isEmpty || observe([.string("slideRows"), .list(new)]) != nil && tick()
    }

    func giveDrafts(of screen: Screen) -> Bool {
        var known: [ObjectIdentifier: [Value]] = [:]
        let new = screen.painter.texts.drafts(in: screen) { way(to: $0, &known) }
        guard new != drafts else { return true }
        drafts = new
        return observe([.string("drafts"), .list(new)]) != nil && tick()
    }

    func uncover(_ spoilers: Spoilers) -> Bool {
        let texts = spoilers.uncovered()
        guard !texts.isEmpty, hasStepped || texts.contains(where: { uncovered[ObjectIdentifier($0.element)] != $0.since }) else { return true }
        var known: [ObjectIdentifier: [Value]] = [:]
        let asked = texts.compactMap { text in way(to: text.element, &known).map { (text, $0) } }
        guard var held = observe([.string("uncover"), .list(asked.map { text, way in
            .list([.list(way), uncovered[ObjectIdentifier(text.element)] == text.since ? .null : .double(text.since)])
        })]) else { return false }
        (uncovered, hasStepped) = ([:], false)
        for (text, _) in asked {
            if held.byte() == 1 { uncovered[ObjectIdentifier(text.element)] = text.since } else { spoilers.forget(text.element) }
        }
        return tick()
    }

    func giveFound(of screen: Screen) -> Bool {
        let turned = hasTurned
        hasTurned = false
        if turned { screen.rowsChanged?() }
        var known: [ObjectIdentifier: [Value]] = [:]
        let new = screen.painter.found.values.joined().compactMap { mark -> Value? in
            guard let e = mark.element, mark.text == e.textRuns, let way = way(to: e, &known) else { return nil }
            let sides = mark.rects.flatMap { [$0.minX, $0.minY, $0.width, $0.height] }, ink = [mark.ink.r, mark.ink.g, mark.ink.b, mark.ink.a]
            return .list([.list(way), .list(ink.map { .double($0) }), .list(sides.map { .double($0) })])
        }
        guard new != found || turned && !new.isEmpty else { return true }
        found = new
        return observe([.string("found"), .list(new)]) != nil && tick()
    }

    func land(_ e: Element) { landing.append(e.link) }

    func skipNextEntrances() { skipsEntrances = true }

    func shownOpacity(of e: Element) -> Double? {
        var known: [ObjectIdentifier: [Value]] = [:]
        guard let way = way(to: e, &known), var answer = observe([.string("shownOpacity"), .list(way), .double(clock.now)]) else { return nil }
        return answer.double()
    }

    func hold(_ e: Element?) { holds.append((e?.link, clock.now)) }

    func giveHolds() -> Bool {
        guard !holds.isEmpty else { return true }
        var known: [ObjectIdentifier: [Value]] = [:]
        let asked = holds
        holds = []
        for hold in asked {
            let way = hold.element?.element.flatMap { self.way(to: $0, &known) }
            guard observe([.string("hold"), way.map { .list($0) } ?? .null, .double(hold.at)]) != nil else { return false }
        }
        return tick()
    }

    func conceal(_ elements: [Element]) -> Bool {
        guard concealsAgain && !elements.isEmpty || !concealed.elementsEqual(elements, by: { $0.element === $1 }) else { return true }
        var known: [ObjectIdentifier: [Value]] = [:]
        let ways = elements.compactMap { way(to: $0, &known).map(Value.list) }
        (concealed, concealsAgain) = (elements.map(\.link), false)
        guard var answer = observe([.string("conceal"), .list(ways)]), let changes = answer.byte() else { return false }
        return changes == 0 || tick()
    }

    func followHost(_ pulses: Pulses) -> Bool {
        skipsEntrances = false
        let running = pulses.running, new = running.filter { pulse in !pulsed.contains { $0.row === pulse.row && $0.start == pulse.start } }
        pulsed = running
        guard !landing.isEmpty || !new.isEmpty else { return true }
        var known: [ObjectIdentifier: [Value]] = [:]
        let ways = landing.compactMap { $0.element.flatMap { way(to: $0, &known) }.map(Value.list) }
        landing = []
        if !ways.isEmpty, observe([.string("landMotions"), .list(ways)]) == nil { return false }
        let signs = new.compactMap { pulse in pulse.row.element.map { Value.list([.int(0), .string($0.style.id), .double(pulse.start)]) } }
        if !signs.isEmpty, let page {
            let packet = LoomRustPacket(.list(signs)).bytes
            guard page.use({ loom_page_point_out($0, packet, packet.count) }).state == LOOM_BRIDGE_DONE else { return false }
        }
        return tick()
    }

    func revealFocus(_ element: Element) {
        var known: [ObjectIdentifier: [Value]] = [:]
        if let path = way(to: element, &known) { _ = send([[.int(19), .list(path)]], at: .zero, modifiers: 0) }
    }

    func ghost(of row: Element) -> RowGhost? {
        var known: [ObjectIdentifier: [Value]] = [:]
        guard let way = way(to: row, &known), var reader = observe([.string("watchRow"), .list(way)]), let id = reader.integer(8) else { return nil }
        recordsRows = true
        return RowGhost(Int(bitPattern: UInt(id)), self)
    }

    private func recordRows() {
        guard recordsRows, let page, let surface else { return }
        recordsRows = false
        guard tick() else { return }
        loom_host_page_begin()
        _ = loom_host_page_draw(page.id, Float(surface.size.width), Float(surface.size.height), Float(surface.scale))
    }

    func fade(_ ghost: RowGhost, as id: AnyHashable, at place: CGPoint, duration: Double, start: Double) {
        recordRows()
        ghost.page = nil
        ghosts = ghosts.filter { $0.value.until > start }
        ghosts[id] = (ghost.id, start + duration)
        fades.append((ghost.id, [.string("fadeRow"), .int(ghost.id), .double(Double(place.x)), .double(Double(place.y)), .double(start), .double(duration)]))
    }

    func removeGhosts(_ ids: Set<AnyHashable>) { drop(ids.compactMap { ghosts.removeValue(forKey: $0)?.row }) }

    private func drop(_ rows: [Int]) {
        fades.removeAll { rows.contains($0.row) }
        if !rows.isEmpty { _ = observe([.string("dropRows"), .list(rows.map { .int($0) })]) }
    }

    private func tick() -> Bool {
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

    fileprivate func observe(_ command: [Value]) -> LoomRustReader? { page?.observe(command) }

    private func turnsItself(_ pager: Element) -> Bool { pager.isPager && (heldPagers[ObjectIdentifier(pager)] == true || pager.pagerOffset == 0 && pager.revealAnimationFrom.isNaN) }

    func syncPagers(_ runtime: LoomRuntime) -> Bool {
        guard pagerStepped || !heldPagers.isEmpty else { return false }
        pagerStepped = false
        var moved = false
        for (pager, place) in places(runtime) where pager.isPager {
            let id = ObjectIdentifier(pager)
            guard pager.pagerKeep >= 0 || pager.pagerOffset != 0 || !pager.revealAnimationFrom.isNaN || place.offset.x != pager.scrollOffset.x || heldPagers[id] != nil else { continue }
            let before = (pager.scrollOffset.x, pager.pagerKeep)
            if var layout = observe([.string("pagerLayout"), .int(place.instance)]), layout.count() != nil, layout.byte() != nil, layout.count() == pager.pageCount, let selected = layout.count(), let kept = layout.count() {
                pager.adoptPager(selected: selected - 1, keeping: kept - 1)
            }
            var slide = observe([.string("slidePosition"), .int(place.instance)])
            let x = slide?.double().map { CGFloat($0) }
            let next = pager.clampedScrollOffset(x ?? place.offset.x)
            (pager.scrollOffset.x, pager.pagerOffset, pager.revealAnimationFrom) = (next, pager.pagerOffset(showing: next), .nan)
            heldPagers[id] = x != nil ? true : pager.pagerKeep >= 0 ? false : nil
            moved = moved || before != (next, pager.pagerKeep)
        }
        return moved
    }

    @discardableResult
    func readMotion(turnedAt time: Double? = nil) -> Bool {
        guard let page, let bytes = try? page.use({ loom_page_motion($0) }).bytes(), let motion = LoomRustScroll.read(motion: bytes) else { return false }
        pagerStepped = true
        if let time, let list = zip(scrolls, motion.scrolls).first(where: { $0.instance == $1.instance && $0.node == $1.node && $0.offset.y != $1.offset.y }) { turned = (list.0.instance, time) }
        hasRow = motion.flags & 32 != 0
        rowsChanged = rowsChanged || motion.flags & 16 != 0
        clearsTokens = motion.flags & 64 != 0
        if scrolls.map(\.offset) != motion.scrolls.map(\.offset) { (hasTurned, listsMoved, concealsAgain) = (true, true, true) }
        (isMoving, isSwiping, deadline, scrolls) = (motion.flags & 1 != 0, motion.flags & 8 != 0, motion.deadline, motion.scrolls)
        return true
    }

}

extension Screen {
    var rustRowHole: Int? {
        guard rustHoldsRow, var row = hostedPage?.observe([.string("rowHole")]) else { return nil }
        return row.count()
    }

    func updateHostedPage(_ size: CGSize, scale: Double, time: Double) -> String? {
        let runtime = self.runtime
        #if !LOOM_NO_SWIFT_ENGINE
        if hostedPage == nil, document.uses(.physics), document.uses(.body, .joint, .game) { return "host physics bodies" }
        if painter.isStage { return "stage" }
        if painter.holdsContent { return "a view lies under the page" }
        if reorder != nil, hostedPage?.hasRow != true || painter.art != nil && document.nodes.contains(where: { $0.kind == .image }) { return "rows are dragged" }
        if painter.swipes.tracks, hostedPage?.shows(runtime, theme) != true { return "scrolling" }
        if frameRoot?.flights?.isIdle == false, frameRoot === self || document.hasFlightTargets || document.uses(.flightSource) { return "a view flies" }
        if !scrollActions.isIdle && !runtime.hasGeometryBindings || wheelRoll != nil || hostedPage == nil && (elasticEdge != nil || painter.scrolled.map { indicator($0.element) > 0 } == true) { return "scrolling" }
        if !pageSwipes.isEmpty || !slides.isEmpty || hostedPage == nil && painter.strips.contains(where: { $0.element?.revealAnimationFrom.isNaN == false }) { return "pages turn" }
        if !nested.isEmpty { return "child page" }
        if runtime.pageResourceLists == nil { return "prepared rows" }
        if embedded != nil || !inLayers.isEmpty || painter.art != nil, document.nodes.contains(where: { $0.kind == .media }) { return "embedded media" }
        painter.artworks = [:]
        for case let (element?, parts) in painter.layers.values {
            guard let id = LayerPart.picture(of: parts, filling: element.frame.size), painter.artworks.updateValue(id, forKey: Painter.source(element)) ?? id == id else { return "layers of the app" }
        }
        if painter.menu != nil || painter.field != nil || painter.timeEntry != nil { return "open menu or field" }
        if focused != nil, document.uses(.aboveNatives) { return "keyboard focus over raised views" }
        if !painter.lights.isEmpty { return "lit row" }
        if !overlayEffects.isIdle { return "an effect plays" }
        if painter.holdsRaised, hostRaisesOverViews { return "a view lies under a raised part" }
        #endif
        takeUpdates(in: size)
        if runtime.pageSession != nil, !scrollActions.isIdle {
            hostedPage?.isAwake = true
            guard hostedPage?.settle() != false else { return "pending scroll" }
            _ = scrollActions.update(self, session: session, time: time)
        }
        session.engine.scale = CGFloat(scale)
        painter.scale = CGFloat(scale)
        let held = hostedPage ?? RustHostedPage(clock, painter.swipes)
        if let stable = held.stableArtworks(painter.artworks) { painter.artworks = stable }
        if runtime.hasGeometryBindings, session.awaitsRows { session.buildMoreRows() }
        let hear = {
            if held.followRows(self.session, in: size) { return }
            if held.holdsLists { held.wake(includingSwipes: false) { self.relayout() } }
            self.runHandlers(in: size, at: time)
        }
        if needsSwiftLayout || (physicsSimulation != nil || holdsInput) && (runtime.hasPendingChanges || runtime.hasDeferredRust) { hear() }
        hostedPage = held
        held.revealsFocus = followFocus { held.wake { self.relayout() } }
        if !RustHostedPage.rustOnly, painter.field != nil || painter.timeEntry != nil { return "open menu or field" }
        held.rowRules = .init(fades: session.hostRules.fadesOffscreenMoves, backdrop: session.hostRules.moveBackdrop)
        let flags = rustFlags | 16 | (painter.glass.keyWindow() ? 0 : 64) | (painter.isActive() ? 512 : 0) | (painter.nativeControls.contains(.textField) ? 128 : 0)
        let insets = hostingView?.hostScrollInsets ?? fittedList.map { (top: $0.contentInsetTop, bottom: $0.contentInsetBottom) }
        let step = { held.update(runtime, palette: self.theme, type: self.type, names: self.hostingView?.registeredTextNames, size: size, scale: scale, time: time, flags: flags, insets: insets, pause: self.hostLoopPause, layout: { self.relayout() }) }
        let places = held.scrolls.map(\.offset)
        guard step() else { return held.reason ?? "page refused" }
        session.engine.hostedSession = held.session
        held.retireArtworkSlots()
        if needsSwiftLayout, !places.isEmpty, places != held.scrolls.map(\.offset) {
            hear()
            guard step() else { return held.reason ?? "page refused" }
        }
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
        let paths = scrollPathPage() === self ? nil : painter.scrollPaths
        paths?.follow(self)
        guard held.followPage(at: paths.map(\.offset)) else { return held.reason ?? "scroll path of another page" }
        painter.rowMoves.removeSettled(at: time)
        guard held.ring(focused) else { return "keyboard focus" }
        guard held.startSlides(), held.giveDrafts(of: self), held.giveFound(of: self) else { return held.reason ?? "moved rows" }
        guard held.uncover(type.spoilers) else { return held.reason ?? "uncovered text" }
        held.retireRows()
        if let pins = painter.rowPins, !pins.update(self, on: held, again: step) { return held.reason ?? "pinned views" }
        guard held.conceal(painter.concealedElements + (painter.flights?.concealed.filter(isShown) ?? [])), held.giveHolds() else { return held.reason ?? "views that the app hides or holds" }
        painter.pulses.removeSettled(at: time)
        guard held.followHost(painter.pulses) else { return held.reason ?? "motion of the app" }
        guard held.mark(painter.selection, painter.selectionInk(of:)) else { return held.reason ?? "marked text" }
        if wantedFocus != nil, hasKeyboard(), !(Self.rustKeys && held.takesKeys) { return "keyboard focus" }
        return nil
    }

    func inputRustPage(_ handle: UInt64, _ size: CGSize, scale: Double, at p: CGPoint, events: [[Value]]) -> (consumed: Bool, moved: Bool) {
        let grid = RenderWindows.current.grid(density: scale)
        let surface: [Value] = [.double(Double(size.width)), .double(Double(size.height)), .double(rustPageNow), .double(Double(grid.factor)), .double(Double(grid.backing)), .int(hostedPage?.surface?.flags ?? rustFlags), .null, .int(hostedPage?.surface?.resources ?? 0)] + (hostedPage?.surface?.fields ?? [])
        let at: [Value] = [.double(Double(p.x)), .double(Double(p.y)), .int(Int(scrollModifiers))]
        let packet = LoomRustPacket(.list([.list(surface), .list([]), .list(at), .list(events.map { .list($0) })])).bytes
        guard let data = try? loom_page_input(handle, packet, packet.count).bytes(), data.count >= 9 else { return (false, false) }
        hostedPage?.readMotion(turnedAt: clock.now)
        let looks = (0..<4).reduce(0) { $0 | Int(data[5 + $1]) << (8 * $1) }
        return (data[4] != 0, data.count > 9 + 5 * looks)
    }

    var rustFlags: Int { (theme.isDark ? 1 : 0) | (rightToLeft ? 2 : 0) | (LoomStandardLibrary.reduceMotion ? 4 : 0) | (GlassSetting.reducesTransparency ? 32 : 0) | (painter.isFixture ? 256 : 0) }

    func wheelRustPage(_ handle: UInt64, _ size: CGSize, scale: Double, at p: CGPoint, dx: Double, dy: Double, precise: Bool, phase: Int, momentum: Int, velocity: CGPoint = .zero) -> (consumed: Bool, moved: Bool) {
        let line = precise ? 1 : Self.wheelLineHeight
        let wheel: [Value] = [.int(3), .double(Double(p.x)), .double(Double(p.y)), .double(dx / line), .double(dy / line), .int(phase), .int(momentum), .bool(precise), .int(Int(scrollModifiers)), .bool(painter.swipes.isInverted())]
        var events: [[Value]] = [[.int(9), .bool(Self.rollsWheel), .bool(parent != nil && hostingView == nil)], wheel]
        if velocity != .zero { events.insert([.int(22), .double(Double(velocity.x)), .double(Double(velocity.y))], at: 1) }
        events.insert([.int(23), .bool(hostBounces)], at: 1)
        if hostedPage?.usesSwipes == true {
            let refused = painter.swipes.refusals(dx: dx, dy: dy, precise: precise)
            events.insert([.int(13), .bool(refused.late), .bool(refused.trailing), .bool(refused.leading)], at: 1)
        }
        return inputRustPage(handle, size, scale: scale, at: p, events: events)
    }
}
#endif
