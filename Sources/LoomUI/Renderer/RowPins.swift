import CLoomBridge
import CLoomHost
import Foundation
import LoomCore

final class RowPins {
    private struct Move {
        let start: Double
        let duration: Double
        let curve: LoomTimingCurve
        let progress: [CGFloat], values: [CGFloat]

        func value(at time: Double) -> CGFloat {
            let now = CGFloat(curve.value(at: (time - start) / duration))
            let next = max(1, progress.firstIndex { $0 > now } ?? progress.count - 1), last = next - 1
            return values[last] + (values[next] - values[last]) * (now - progress[last]) / (progress[next] - progress[last])
        }
    }

    private weak var source: Screen?
    private let state = LoomRowPinState()
    private var moves: [ObjectIdentifier: [Move]] = [:]
    private var release: (duration: Double, timing: LoomTiming)?
    private var seen: LoomRowPinScrollView?
    private(set) var moved = false
    private var cancelRest: () -> Void = {}
    private var held: [Element] = []

    var isFollowing: Bool { source != nil }
    var lags: Bool { source != nil && seen != list.map { LoomRowPinScrollView($0.pins) } }

    private func placed(_ e: Element) -> Element {
        guard !held.isEmpty, e.style.rowPin != .null, !held.contains(where: { $0 === e }) else { return e }
        let isTwin = { (other: Element) in other.node == e.node && other.style.rowPin == e.style.rowPin }
        var pins: [LoomRowPinEntry] = []
        LoomRowPinPlan.collect(in: Array(sequence(first: e, next: \.parent)).last ?? e, into: &pins)
        let twins = held.filter(isTwin), place = pins.map(\.element).filter(isTwin).firstIndex { $0 === e }
        return place.flatMap { twins.indices.contains($0) ? twins[$0] : nil } ?? e
    }

    func shift(of e: Element) -> CGFloat? { state.shift(for: placed(e), following: source != nil) }

    func pose(of e: Element, at time: Double) -> (shift: CGFloat, moves: Bool)? {
        let e = placed(e)
        guard let shift = shift(of: e) else { return nil }
        let active = moves[ObjectIdentifier(e)]?.filter { time < $0.start + $0.duration } ?? []
        return (active.reduce(shift) { $0 + $1.value(at: time) }, !active.isEmpty)
    }

    func follow(_ source: Screen?) {
        guard self.source !== source else { return }
        (self.source, moves) = (source, [:])
        state.resetSource()
    }

    func hold(_ screen: Screen) {
        release = nil
        guard state.before == nil else { return }
        _ = place(screen)
        state.hold(list: list?.pins)
    }

    func letGo(duration: Double, timing: LoomTiming) {
        if state.before != nil { release = (duration, timing) }
    }

    func update(_ screen: Screen) {
        (moved, held) = (false, [])
        for pass in 0...4 {
            state.collect(in: screen.runtime.root)
            guard place(screen), pass < 4 else { return }
            screen.layOut()
        }
    }

    #if LOOM_PORTABLE && !os(Android)
    func update(_ screen: Screen, on page: RustHostedPage, again: () -> Bool) -> Bool {
        moved = false
        var window = state.window
        if state.before == nil, moves.isEmpty, let ((scroll, rows), way) = list, way.isEmpty, let old = seen, old.height == scroll.frame.height, old.rows == rows,
           old.offset != scroll.scrollOffset.y, (!screen.runtime.hasHandler("rowPinRows") || window.moved(over: rows, at: scroll.scrollOffset.y, viewport: old.height) == nil),
           page.slidePins([.string("scrollPins"), .double(scroll.scrollOffset.y)], state) {
            let now = LoomRowPinScrollView(scroll: scroll, rows: rows)
            (moved, seen) = (true, now)
            source?.hostedPage?.isAwake = true
            if !noteScroll(now, screen) { return true }
            guard again() else { return false }
        }
        for pass in 0...4 {
            guard let entries = page.pinEntries() else { return false }
            state.collect(entries)
            held = entries.map(\.element)
            guard place(screen), pass < 4 else { break }
            guard again() else { return false }
        }
        let time = screen.clock.advanced
        var moves = false
        let placed = page.placePins(state, scale: screen.painter.scale) { element in
            let now = pose(of: element, at: time)
            moves = moves || now?.moves == true
            return now?.shift
        }
        if moves { screen.painter.again(1.0 / 60) }
        return placed
    }
    #endif

    private func place(_ screen: Screen) -> Bool {
        source?.wakeForReading()
        moves = moves.filter { state.placed[$0.key] != nil }
        let list = list
        seen = source?.runtime.pageSession?.dirty == true ? nil : list.map { LoomRowPinScrollView($0.pins) }
        guard let ((scroll, rows), way) = list else { return false }
        guard state.before == nil || release != nil else { return noteScroll(LoomRowPinScrollView(scroll: scroll, rows: rows), screen) }
        let runtime = screen.runtime, time = screen.clock.advanced, offset = scroll.scrollOffset.y, viewport = scroll.frame.height
        let end = way.last ?? offset
        if let changed = state.updateWindow(rows: rows, at: end, viewport: viewport, in: runtime) { return changed }
        let result = state.place(scroll: scroll, rows: rows, scale: screen.painter.scale, heldAlong: way.isEmpty ? [offset] : way, awayAt: end, allowHop: !screen.reducesMotion) { _, step in
            let id = ObjectIdentifier(step.element)
            if let active = moves[id]?.filter({ time < $0.start + $0.duration }) { moves[id] = active.isEmpty ? nil : active }
            if let hop = step.hop {
                moves[id, default: []].append(Move(start: time, duration: LoomRowPinPlan.hopDuration, curve: LoomTimingCurve(LoomRevealMotion.far), progress: [0, 1], values: [hop, 0]))
            }
        }
        moved = result.moved
        if let release {
            self.release = nil
            let curve = LoomTimingCurve(release.timing)
            for motion in state.release(duration: release.duration, canAnimate: !screen.reducesMotion) {
                moves[ObjectIdentifier(motion.element), default: []].append(Move(start: time, duration: release.duration, curve: curve, progress: motion.progress, values: motion.values))
            }
        }
        let reported = LoomRowPinHeldState.report(result.changes, to: runtime)
        return noteScroll(LoomRowPinScrollView(scroll: scroll, rows: rows), screen) || reported
    }

    private func noteScroll(_ now: LoomRowPinScrollView, _ screen: Screen) -> Bool {
        guard let change = state.scrollState.moved(to: now, handler: screen.runtime.hasHandler("rowPinScroll")) else { return false }
        cancelRest()
        cancelRest = screen.clock.schedule(LoomRowPinScrollState.rest) { [weak self, weak screen] in
            _ = self?.state.scrollState.rested()
            screen?.runtime.handle("rowPinScroll", [.bool(false)])
        }
        guard change.starts else { return false }
        return screen.runtime.handle("rowPinScroll", [.bool(true)])
    }

    private var list: (pins: LoomRowPinList, way: [CGFloat])? {
        guard let source, let scroll = source.runtime.root.firstScrollDescendant else { return nil }
        #if LOOM_PORTABLE && !os(Android)
        if RustHostedPage.rustOnly || source.hostedPage != nil {
            guard let page = source.hostedPage, let place = page.places(source.runtime).first(where: { $0.element === scroll })?.place else { return nil }
            return page.pinRows(place.instance).map { ((scroll, $0.0), $0.1) }
        }
        #endif
        guard let page = source.runtime.pageSession, let handle = page.handle else { return nil }
        let id = Array(scroll.style.id.utf8)
        let instance = loom_scroll_instance(handle.id, id, id.count, !id.isEmpty)
        return Self.pinRows(page, instance, source.clock.advanced).map { ((scroll, $0.0), $0.1) }
    }

    static func pinRows(_ page: LoomRustSession, _ instance: Int, _ time: Double) -> (LoomPinRows, [CGFloat])? {
        guard instance >= 0, var data = page.request([.string("pinRows"), .int(instance), .double(time)], observing: true),
              let way = data.items(minimum: 8, { $0.double().map { CGFloat($0) } }), let rows = LoomPinRows(data) else { return nil }
        return (rows, way)
    }
}

extension Screen {
    func pinRows(to source: Screen?) {
        painter.rowPins?.follow(source)
        loom_host_redraw()
    }

    public func holdRowPins() { painter.rowPins?.hold(self) }

    public func releaseRowPins(duration: Double = 0, timing: LoomTiming = .named("easeOut")) {
        painter.rowPins?.letGo(duration: duration, timing: timing)
        loom_host_redraw()
    }
}
