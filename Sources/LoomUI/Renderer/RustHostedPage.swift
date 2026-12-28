#if os(Linux) || os(Windows)
import CLoomBridge
import Foundation
import LoomBridge
import LoomCore

final class RustHostedPage {
    static var isOn = ProcessInfo.processInfo.environment["TG_RUST_UI_PAGES"] == "1"
    private static var pages: [UInt64: Unowned] = [:], lastHost: UInt64 = 0
    private struct Unowned { weak var page: RustHostedPage? }
    private struct Opening: Equatable { let runtime: ObjectIdentifier, theme: Int, isDark: Bool, locale: String }
    private struct Surface: Equatable { let size: CGSize, scale: Double, flags: Int }
    struct RowRules: Equatable { var fades = false, backdrop: String? }
    private(set) var now = 0.0
    private let swipes: RowSwipes
    private(set) var usesSwipes = false, holdsSwipes = true
    private(set) var isSwiping = false
    private var held: LoomRustSwipe.Held?, swiped: (id: Int, element: Weak)?
    private struct Weak { weak var element: Element? }
    var rowRules = RowRules() { didSet { if rowRules != oldValue { sendRowRules() } } }

    private let host: UInt64, clock: Clock
    private var page: LoomBridgeObject?, opening: Opening?, surface: Surface?
    private var pins: [UInt64: Element] = [:], pinShifts: [UInt64: CGFloat] = [:], pinEntriesRead: [LoomRowPinEntry]?
    private weak var runtime: LoomRuntime?
    private var type: Typesetter?
    private(set) var reason: String?, isMoving = false, deadline = Double.infinity
    private(set) var scrolls: [LoomRustScroll] = []
    private var isAwake = true, rowCounts: [ObjectIdentifier: Int] = [:], turned: (instance: Int, at: Double)?
    private(set) var pulled: [Element] = [], turnedList: (element: Element, at: Double)?
    var flags: Int { surface?.flags ?? 0 }
    var holdsLists: Bool { !isAwake && !scrolls.isEmpty }
    var scrollOffset: CGPoint? { scrolls.first?.offset }

    var handle: UInt64? { page?.id }

    init(_ clock: Clock, _ swipes: RowSwipes) {
        (self.clock, self.swipes) = (clock, swipes)
        swipes.forgetRust()
        Self.lastHost += 1
        host = Self.lastHost
        Self.pages[host] = Unowned(page: self)
    }

    deinit {
        runtime?.setRustSync(false)
        Self.pages[host] = nil
    }

    static func refusal(_ document: Document, _ runtime: LoomRuntime) -> String? {
        if !document.sources.isEmpty { return "sources" }
        if runtime.hasHandler("loadMore") { return "loadMore" }
        if runtime.dropTargets { return "drop target" }
        if document.uses(.scrollPath) { return "scroll path" }
        if Screen.rustWheel, !loomRustControls, document.uses(.reveal, .onSwipe) { return "swipe actions" }
        if Screen.rustWheel, document.nodes.contains(where: { $0.kind == .slider && $0.props.contains { $0.key == .vertical } }) { return "vertical slider" }
        if document.nodes.contains(where: { $0.kind.isScroll }) {
            if !Screen.rustWheel { return "scrolling" }
            if Screen.needsSwiftLayout(document, runtime) { return "scrolling with geometry, busy, change or appearance handlers" }
            if document.nodes.contains(where: { $0.kind.isScroll && holdsField($0, document.nodes) }) { return "field in a list" }
            let watched: [PropKey] = [.onScroll, .scrollBinding, .pager, .onMove]
            if document.nodes.contains(where: { $0.props.contains { watched.contains($0.key) } }) { return "scroll handler, position, pages or movable rows" }
        }
        for node in document.nodes {
            switch node.kind {
            case .textField where RustHostedPage.typesInto(node) && !["key", "fieldKey", "paste"].contains(where: runtime.hasHandler): break
            case .textField, .searchField, .tokenField, .timePicker, .codeField, .keyEntry: return "field"
            case .scene3D: return "game or 3D scene"
            case .media: return "media"
            default: break
            }
            if node.props.contains(where: { $0.key == .physics }) { return "game or 3D scene" }
        }
        return nil
    }

    private static func holdsField(_ node: Node, _ nodes: [Node]) -> Bool {
        node.children.contains { nodes.indices.contains(Int($0)) && (nodes[Int($0)].kind == .textField || holdsField(nodes[Int($0)], nodes)) }
    }

    static func typesInto(_ node: Node) -> Bool {
        let held: [PropKey] = [.onChange, .onTap, .onFocus, .secure, .limit, .allow]
        return Screen.rustKeys && !node.props.contains { prop in held.contains(prop.key) }
    }

    private static func opening(_ runtime: LoomRuntime, _ palette: Palette) -> Opening {
        Opening(runtime: ObjectIdentifier(runtime), theme: palette.identity, isDark: palette.isDark, locale: runtime.environment?.localized("Language.Name") ?? "")
    }

    func shows(_ runtime: LoomRuntime, _ palette: Palette) -> Bool { opening == Self.opening(runtime, palette) }

    func update(_ runtime: LoomRuntime, palette: Palette, type: Typesetter, trust: LoomTrust, size: CGSize, scale: Double, time: Double, flags: Int, layout: () -> Void) -> Bool {
        self.type = type
        now = time
        let next = Self.opening(runtime, palette)
        let nextSurface = Surface(size: size, scale: scale, flags: flags)
        if next != opening {
            if page != nil {
                wake(layout)
                swipes.forgetRust()
                holdsSwipes = true
            }
            opening = next
            self.runtime = runtime
            return open(runtime, palette, trust, nextSurface) && settle()
        }
        guard page != nil else { return false }
        guard settle(nextSurface) else { return false }
        runtime.deferFlushForRust()
        let events = runtime.takeRustEvents()
        if events.isEmpty, nextSurface == surface, !isMoving, deadline > time { return true }
        return step(nextSurface, events, [])
    }

    private func step(_ next: Surface, _ events: [Value], _ scrolls: [Value]) -> Bool {
        guard let page else { return false }
        surface = next
        pinEntriesRead = nil
        let packet = Self.packet(.list([.list(values(next)), .list([]), .list(events), .list(scrolls)]))
        reason = nil
        let answer = page.use { loom_page_advance($0, packet, packet.count) }
        guard answer.state == LOOM_BRIDGE_DONE else {
            reason = reason ?? "step refused"
            return false
        }
        return readMotion(turnedAt: events.isEmpty && scrolls.isEmpty ? now : nil)
    }

    func send(_ events: [[Value]], at p: CGPoint, modifiers: UInt32) -> [UInt8]? {
        guard settle(), let page, let surface else { return nil }
        let at: [Value] = [.double(Double(p.x)), .double(Double(p.y)), .int(Int(modifiers))]
        let packet = Self.packet(.list([.list(values(surface)), .list([]), .list(at), .list(events.map { .list($0) })]))
        pinEntriesRead = nil
        guard let data = try? page.use({ loom_page_input($0, packet, packet.count) }).bytes() else { return nil }
        _ = readMotion()
        return data
    }

    func point(_ events: [[Value]], at p: CGPoint, modifiers: UInt32) -> (redraws: Bool, cursor: UInt32??) {
        guard let data = send(events, at: p, modifiers: modifiers), data.count >= 9 else { return (false, nil) }
        let number = { (start: Int) in (0..<4).reduce(UInt32(0)) { $0 | UInt32(data[start + $1]) << (8 * $1) } }
        let looks = Int(number(5))
        var cursor: UInt32??
        for start in stride(from: 9, to: 9 + 5 * looks, by: 5) where data[start] == 4 {
            let kind = number(start + 1)
            cursor = .some(kind == .max ? nil : kind)
        }
        return (data.count > 9 + 5 * looks, cursor)
    }

    private func places(_ runtime: LoomRuntime) -> [(element: Element, place: LoomRustPlace)] {
        var known: [Int32: [Element]] = [:]
        let keep = { (element: Element) in if element.kind.isScroll { known[element.node, default: []].append(element) } }
        keep(runtime.root)
        runtime.root.forEachDescendant(keep)
        return scrolls.compactMap { scroll in
            var same = known[scroll.node] ?? []
            if same.count > 1 || scrolls.contains(where: { $0.node == scroll.node && $0.instance != scroll.instance }) {
                guard let locals = locals(scroll.instance) else { return nil }
                same = same.filter { $0.locals.elementsEqual(locals) }
            }
            return same.count == 1 ? (same[0], LoomRustPlace(same[0], scroll, lists: runtime.lazyForEaches)) : nil
        }
    }

    private func locals(_ instance: Int) -> [Value]? {
        guard var reader = observe([.string("field"), .int(instance)]), reader.slice(4) != nil else { return nil }
        return reader.values()
    }

    private func ask(_ request: [Value]) -> [Value]? {
        guard var reader = observe(request) else { return nil }
        return reader.values()
    }

    private func rows(_ node: Int32) -> (rust: [(id: Int, locals: [Value])], swift: [Element]) {
        var elements: [Element] = []
        runtime?.root.forEachDescendant { if $0.node == node { elements.append($0) } }
        return ((ask([.string("rows"), .int(Int(node))]) ?? []).compactMap {
            guard case let .list(row) = $0, row.count == 2, case let .int(id) = row[0], case let .list(locals) = row[1] else { return nil }
            return (id, locals)
        }, elements)
    }

    private func pairs(_ node: Int32, with locals: (_ rust: [(id: Int, locals: [Value])]) -> [Value]?) -> [(id: Int, element: Element)] {
        let (rust, swift) = rows(node)
        guard let locals = locals(rust) else { return [] }
        let ids = rust.filter { $0.locals == locals }, elements = swift.filter { $0.locals.elementsEqual(locals) }
        return ids.count == elements.count ? zip(ids, elements).map { ($0.id, $1) } : []
    }

    private func element(_ id: Int, _ node: Int32) -> Element? {
        if let swiped, swiped.id == id, let e = swiped.element.element, e.parent != nil { return e }
        let found = pairs(node) { $0.first { $0.id == id }?.locals }.first { $0.id == id }?.element
        if let found { swiped = (id, Weak(element: found)) }
        return found
    }

    func takeSwipes() {
        guard usesSwipes, !holdsSwipes, isSwiping || !swipes.isEmpty, let read = ask([.string("swipes")]).flatMap(LoomRustSwipe.read) else { return }
        holdsSwipes = true
        held = read.held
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
        guard usesSwipes, holdsSwipes, let page else { return false }
        holdsSwipes = false
        let rows = swipes.given { e in pairs(e.node) { _ in Array(e.locals) }.first { $0.element === e }?.id }
        guard isSwiping || !rows.isEmpty else { return false }
        let packet = Array("LPS1".utf8) + Self.packet(.list([.string("swipes"), .list(rows.map(\.value))]))
        return (try? page.use { loom_page_advance($0, packet, packet.count) }.bytes()) != nil
    }

    func wake(_ layout: () -> Void) {
        wakeScrolls(layout)
        takeSwipes()
    }

    private func wakeScrolls(_ layout: () -> Void) {
        runtime?.restoreDeferredFlush()
        guard !isAwake, let runtime, !scrolls.isEmpty else {
            isAwake = true
            return layout()
        }
        isAwake = true
        (pulled, turnedList) = ([], nil)
        var adopted: Set<Int> = []
        for pass in 0 ..< 5 {
            var moved = false
            for case (let element, var place) in places(runtime) {
                if adopted.insert(place.instance).inserted {
                    let old = element.scrollOffset, known = element.kind == .scroll ? place.distance(deferred: false).map { element.scrollPosition - $0 }.flatMap { abs($0 - place.offset.y) > 0.01 ? $0 : nil } : nil
                    if element.overscroll != 0 { element.settleScroll(at: element.clampedScrollOffset(element.scrollPosition)) }
                    _ = element.adoptRustScroll(content: known == nil ? place.content : element.contentSize, size: place.size, offset: CGPoint(x: place.offset.x, y: known ?? place.offset.y))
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
        }
        rowCounts = Dictionary(uniqueKeysWithValues: places(runtime).map { (ObjectIdentifier($0.element), $0.place.count) })
    }

    func settle() -> Bool {
        now = clock.now
        return settle(nil)
    }

    private func settle(_ next: Surface?) -> Bool {
        var gave = giveSwipes()
        guard isAwake || gave else { return true }
        defer { (isAwake, rowCounts) = (false, [:]) }
        for _ in 0 ..< 4 {
            guard let surface = next ?? surface, let runtime, gave || !scrolls.isEmpty else { return true }
            let requests = !isAwake ? [] : places(runtime).compactMap { element, place in rowCounts[ObjectIdentifier(element)] ?? place.count == place.count ? place.request(deferred: false, holdsPull: true) : nil }
            if requests.isEmpty, !gave { return true }
            gave = false
            guard step(surface, [], requests) else { return false }
        }
        return true
    }

    private func values(_ s: Surface) -> [Value] {
        let grid = RenderWindows.current.grid(density: s.scale)
        return [.double(Double(s.size.width)), .double(Double(s.size.height)), .double(now), .double(Double(grid.factor)), .double(Double(grid.backing)), .int(s.flags), .null, .int(1)]
    }

    private func open(_ runtime: LoomRuntime, _ palette: Palette, _ trust: LoomTrust, _ surface: Surface) -> Bool {
        page = nil
        (pins, pinShifts, pinEntriesRead) = ([:], [:], nil)
        reason = nil
        self.surface = surface
        (usesSwipes, isSwiping, held, swiped) = (runtime.document.uses(.reveal, .onSwipe), false, nil, nil)
        let document = [UInt8](runtime.document.withoutBehaviour().encoded())
        var colors: [String: Value] = [:]
        for (name, ink) in palette.colors { colors[name] = .list([ink.r, ink.g, ink.b, ink.a].map { .double(min(1, max(0, $0))) }) }
        runtime.setRustSync(true)
        let packet = Self.packet(.list([.list(values(surface)), .list(bindings(runtime, trust)), .list(runtime.slots.enumerated().map { .list([.int($0.offset), $0.element]) }), .record(colors), .null, .string("drawsPins")]))
        page = try? LoomBridgeObject(loom_page_open_hosted(document, document.count, UInt32(trust.rawValue), packet, packet.count, host, Self.ask))
        guard page != nil else {
            reason = reason ?? "open refused"
            return false
        }
        if rowRules != RowRules() { sendRowRules() }
        return readMotion()
    }

    private func sendRowRules() {
        let packet = Array("LPS1".utf8) + Self.packet(.list([.string("rowMoves"), .int(rowRules.fades ? 1 : 0), rowRules.backdrop.map { .string($0) } ?? .null]))
        _ = try? page?.use { loom_page_advance($0, packet, packet.count) }.bytes()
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

    private func tick() -> Bool {
        let packet = Array("LPI0".utf8) + (0..<8).map { UInt8(truncatingIfNeeded: now.bitPattern >> (8 * $0)) }
        return page?.use { loom_page_advance($0, packet, packet.count) }.state == LOOM_BRIDGE_DONE && readMotion()
    }

    private func observe(_ command: [Value]) -> LoomRustReader? {
        let packet = Self.packet(.list(command))
        return (try? page?.use { loom_page_observe($0, packet, packet.count) }.bytes()).map { LoomRustReader($0) }
    }

    @discardableResult
    func readMotion(turnedAt time: Double? = nil) -> Bool {
        guard let page, let bytes = try? page.use({ loom_page_motion($0) }).bytes(), let motion = LoomRustScroll.read(motion: bytes) else { return false }
        if let time, let list = zip(scrolls, motion.scrolls).first(where: { $0.instance == $1.instance && $0.node == $1.node && $0.offset.y != $1.offset.y }) { turned = (list.0.instance, time) }
        (isMoving, isSwiping, deadline, scrolls) = (motion.flags & 1 != 0, motion.flags & 8 != 0, motion.deadline, motion.scrolls)
        return true
    }

    private static let ask: @convention(c) (UInt64, UInt32, UInt64, Int) -> Void = { host, kind, request, length in
        var bytes = [UInt8](repeating: 0, count: length)
        guard loom_bridge_read(request, &bytes, length), let page = pages[host]?.page else { return }
        if kind == 4 {
            page.reason = String(decoding: bytes, as: UTF8.self)
        } else if let answer = page.answer(kind, LoomRustReader(bytes)) {
            _ = loom_page_answer(request, answer, answer.count)
        }
    }

    private func answer(_ kind: UInt32, _ request: LoomRustReader) -> [UInt8]? {
        var request = request
        switch kind {
        case 0, 6:
            guard let width = request.double(), kind == 6 || request.integer(8) != nil, let type,
                  let rows = request.rows(), let made = Element.detached(rows, vectors: [], contentOnly: true) else { return nil }
            let maxWidth: CGFloat = width.isFinite ? CGFloat(width) : .greatestFiniteMagnitude
            return withExtendedLifetime(made.ancestors) {
                guard kind == 0 else { return type.measureControl(made.element, maxWidth: maxWidth).map(Self.packet) }
                var out = Self.packet(type.measureText(made.element, maxWidth: maxWidth))
                out[5] = 3
                out.append(type.textBrokeLines(made.element).map { $0 ? 2 : 1 } ?? 0)
                return out
            }
        case 1:
            guard let type, let rows = request.rows(), let made = Element.detached(rows, vectors: [], contentOnly: true) else { return nil }
            return withExtendedLifetime(made.ancestors) { Self.packet(type.imageSize(made.element)) }
        case 2:
            guard let name = request.text(), let args = request.values(), let value = runtime?.answer(function: name, args) else { return nil }
            return Self.packet(value)
        case 3:
            guard let code = request.byte(), let args = request.values(), let value = runtime?.answer(builtin: code, args) else { return nil }
            return Self.packet(value)
        default: return nil
        }
    }

    private func bindings(_ runtime: LoomRuntime, _ trust: LoomTrust) -> [Value] {
        runtime.document.functions.flatMap { name in
            runtime.functions(named: name).filter { trust.allows($0.access) }.map { f in
                .list([.string(name), .int(Int(f.kind.rawValue)), .int(Int(f.access.rawValue)), .int(f.arity.lowerBound), .int(f.arity.upperBound)])
            }
        }
    }

    private static func packet(_ size: CGSize) -> [UInt8] { LoomRustPacket.size(size) }
    private static func packet(_ value: Value) -> [UInt8] { LoomRustPacket(value).bytes }
}

extension Screen {
    func updateHostedPage(_ size: CGSize, scale: Double, time: Double) -> String? {
        let runtime = self.runtime, identity = ObjectIdentifier(runtime)
        if let refused = hostedRefusal, refused.runtime == identity { return refused.reason }
        func refuse(_ reason: String) -> String {
            hostedRefusal = (identity, reason)
            return reason
        }
        if hostedPage == nil, let reason = RustHostedPage.refusal(document, runtime) { return refuse(reason) }
        if painter.isStage { return "stage" }
        if reorder != nil { return "rows are dragged" }
        if painter.swipes.tracks, hostedPage?.shows(runtime, theme) != true { return "scrolling" }
        if frameRoot?.flights?.isIdle == false, frameRoot === self || document.hasFlightTargets || document.uses(.flightSource) { return "a view flies" }
        if !scrollActions.isIdle || wheelRoll != nil || hostedPage == nil && (elasticEdge != nil || painter.scrolled.map { indicator($0.element) > 0 } == true) { return "scrolling" }
        if !nested.isEmpty { return "child page" }
        if painter.menu != nil || painter.field != nil { return "open menu or field" }
        if focused != nil { return "keyboard focus" }
        if !painter.lights.isEmpty { return "lit row" }
        clock.advance(to: time, with: clock)
        takeUpdates()
        if publishedSize != size {
            publishedSize = size
            runtime.publishViewSize(size)
        }
        session.engine.scale = CGFloat(scale)
        painter.scale = CGFloat(scale)
        if needsSwiftLayout { runHandlers(in: size, at: time) }
        let held = hostedPage ?? RustHostedPage(clock, painter.swipes)
        hostedPage = held
        held.rowRules = .init(fades: session.hostRules.fadesOffscreenMoves, backdrop: session.hostRules.moveBackdrop)
        let flags = (theme.isDark ? 1 : 0) | (rightToLeft ? 2 : 0) | (LoomStandardLibrary.reduceMotion ? 4 : 0) | 16 | (GlassSetting.reducesTransparency ? 32 : 0) | (!painter.glass.keyWindow() ? 64 : 0)
        let step = { held.update(runtime, palette: self.theme, type: self.type, trust: self.trust, size: size, scale: scale, time: time, flags: flags, layout: { self.relayout() }) }
        guard step() else { return refuse(held.reason ?? "page refused") }
        if !painter.swipes.isEmpty || held.isSwiping {
            held.followSwipes { held.wake { relayout() } }
            if held.holdsSwipes { _ = held.settle() }
            painter.swipes.playIcons()
        }
        if let pins = painter.rowPins, !pins.update(self, on: held, again: step) { return refuse(held.reason ?? "pinned views") }
        return nil
    }

    func inputRustPage(_ handle: UInt64, _ size: CGSize, scale: Double, at p: CGPoint, events: [[Value]]) -> (consumed: Bool, moved: Bool) {
        let grid = RenderWindows.current.grid(density: scale)
        let surface: [Value] = [.double(Double(size.width)), .double(Double(size.height)), .double(rustPageNow), .double(Double(grid.factor)), .double(Double(grid.backing)), .int(hostedPage?.flags ?? rustFlags), .null, .int(hostedPage == nil ? 0 : 1)]
        let at: [Value] = [.double(Double(p.x)), .double(Double(p.y)), .int(Int(scrollModifiers))]
        let packet = LoomRustPacket(.list([.list(surface), .list([]), .list(at), .list(events.map { .list($0) })])).bytes
        guard let data = try? loom_page_input(handle, packet, packet.count).bytes(), data.count >= 9 else { return (false, false) }
        hostedPage?.readMotion(turnedAt: clock.now)
        let looks = (0..<4).reduce(0) { $0 | Int(data[5 + $1]) << (8 * $1) }
        return (data[4] != 0, data.count > 9 + 5 * looks)
    }

    var rustFlags: Int { (theme.isDark ? 1 : 0) | (rightToLeft ? 2 : 0) | (LoomStandardLibrary.reduceMotion ? 4 : 0) | (GlassSetting.reducesTransparency ? 32 : 0) }

    func wheelRustPage(_ handle: UInt64, _ size: CGSize, scale: Double, at p: CGPoint, dx: Double, dy: Double, precise: Bool, phase: Int, momentum: Int) -> (consumed: Bool, moved: Bool) {
        let line = precise ? 1 : Self.wheelLineHeight
        let wheel: [Value] = [.int(3), .double(Double(p.x)), .double(Double(p.y)), .double(dx / line), .double(dy / line), .int(phase), .int(momentum), .bool(precise), .int(Int(scrollModifiers)), .bool(painter.swipes.isInverted())]
        var events: [[Value]] = [[.int(9), .bool(Self.rollsWheel)], wheel]
        if hostedPage?.usesSwipes == true {
            let refused = painter.swipes.refusals(dx: dx, dy: dy, precise: precise)
            events.insert([.int(13), .bool(refused.late), .bool(refused.trailing), .bool(refused.leading)], at: 1)
        }
        return inputRustPage(handle, size, scale: scale, at: p, events: events)
    }

    func wheelRolls(_ handle: UInt64, _ size: CGSize, scale: Double, _ on: Bool) -> (consumed: Bool, moved: Bool) {
        inputRustPage(handle, size, scale: scale, at: .zero, events: [[.int(9), .bool(on)]])
    }

    func rollRustPage(_ handle: UInt64, _ size: CGSize, scale: Double) -> (consumed: Bool, moved: Bool) {
        return inputRustPage(handle, size, scale: scale, at: .zero, events: [[.int(10)]])
    }
}
#endif
