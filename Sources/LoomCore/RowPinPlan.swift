import CLoomBridge
import Foundation
import LoomGeometry

public struct LoomRowPinSpec: Equatable {
    public enum Edge: String { case top, bottom }

    public let id: String
    public enum Reach: Equatable { case row(Value), before(Value), end }

    public let from: Value
    public let reach: Reach
    public let line, top, bottom: CGFloat
    public let edge: Edge
    public let level: Int

    public init?(_ value: Value) {
        guard case let .record(fields) = value, let from = fields["from"], from != .null else { return nil }
        func number(_ name: String) -> CGFloat { fields[name]?.asFiniteDouble.map { CGFloat($0) } ?? 0 }
        self.from = from
        if let until = fields["until"] { reach = until == .null ? .end : .before(until) }
        else { reach = .row(fields["to"].flatMap { $0 == .null ? nil : $0 } ?? from) }
        id = fields["id"]?.asString ?? ""
        (line, top, bottom) = (number("line"), number("top"), number("bottom"))
        edge = fields["edge"]?.asString.flatMap(Edge.init) ?? .top
        level = fields["level"]?.asInt ?? 0
    }

    public func pin(in rows: LoomPinRows, height: CGFloat, viewport: CGFloat) -> LoomSpanPin? {
        guard let first = rows.index(of: from) else { return nil }
        let end: CGFloat
        switch reach {
        case .end: guard let last = rows.bottom(of: rows.offsets.count - 1) else { return nil }; end = last
        case let .row(key):
            guard let last = key == from ? first : rows.index(of: key), last >= first, let y = rows.bottom(of: last) else { return nil }
            end = y
        case let .before(key):
            guard let next = rows.index(of: key), next > first else { return nil }
            end = rows.offsets[next]
        }
        return LoomSpanPin(start: rows.origin + rows.offsets[first] + top, end: rows.origin + end - bottom,
                           height: height, line: edge == .top ? line : viewport - line - height)
    }
}

public struct LoomPinRows: Equatable {
    public let offsets, heights: [CGFloat]
    public let origin: CGFloat
    private var indices: [Value: Int]

    public init(offsets: [CGFloat], heights: [CGFloat], origin: CGFloat, indices: [Value: Int]) {
        (self.offsets, self.heights, self.origin, self.indices) = (offsets, heights, origin, indices)
    }

    package private(set) var displayed: [Int: Value] = [:]
    package init?(_ reply: LoomRustReader?, mounted: Bool = false) {
        guard var reader = reply, let shown = mounted ? reader.counts() : [],
              let origin = reader.double(), let count = reader.count() else { return nil }
        var offsets: [CGFloat] = [], heights: [CGFloat] = []
        for _ in 0..<count {
            guard let offset = reader.double(), let height = reader.double() else { return nil }
            offsets.append(offset); heights.append(height)
        }
        let visible = Set(shown)
        self.init(offsets: offsets, heights: heights, origin: origin, indices: [:])
        for index in 0..<count {
            guard let key = reader.value() else { return nil }
            if indices[key] == nil { indices[key] = index }
            if visible.contains(index) { displayed[index] = key }
        }
    }

    public func index(of key: Value) -> Int? {
        indices[key].flatMap { $0 < min(offsets.count, heights.count) ? $0 : nil }
    }

    func bottom(of row: Int) -> CGFloat? {
        offsets.indices.contains(row) && heights.indices.contains(row) ? offsets[row] + heights[row] : nil
    }

    public func keepsRow(of old: LoomPinRows, from top: CGFloat, to bottom: CGFloat, movedBy way: CGFloat) -> Bool {
        guard let seen = old.rows(from: top, to: bottom) else { return false }
        return old.indices.contains { key, row in
            seen.contains(row) && index(of: key).map { abs(origin + offsets[$0] - old.origin - old.offsets[row] - way) < 0.01 } == true
        }
    }

    public func rows(from top: CGFloat, to bottom: CGFloat) -> ClosedRange<Int>? {
        guard !offsets.isEmpty, offsets.count == heights.count else { return nil }
        let start = min(offsets.count - 1, offsets.indices.prefixEnd { origin + offsets[$0] + heights[$0] <= top })
        let end = offsets.prefixEnd { origin + $0 < bottom } - 1
        return start ... max(start, end)
    }
}

public struct LoomRowPinWindow: Equatable {
    public private(set) var rows: ClosedRange<Int>?
    private var count = 0

    public mutating func moved(over list: LoomPinRows, at offset: CGFloat, viewport: CGFloat) -> ClosedRange<Int>? {
        let slack = viewport / 4
        guard let near = list.rows(from: offset - slack, to: offset + viewport + slack) else { return nil }
        if count == list.offsets.count, let rows, rows.lowerBound <= near.lowerBound, rows.upperBound >= near.upperBound { return nil }
        guard let wide = list.rows(from: offset - viewport, to: offset + viewport * 2) else { return nil }
        count = list.offsets.count
        rows = wide
        return wide
    }
}

public struct LoomRowPinHeldChange: Equatable {
    public let id: String
    public let held, away: Bool
}

public struct LoomRowPinHeldState {
    fileprivate var floating: [String: Bool] = [:]

    public mutating func update(_ now: [String: Bool]) -> [LoomRowPinHeldChange] {
        let old = floating
        guard old != now else { return [] }
        floating = now
        let removed = old.keys.filter { now[$0] == nil }.sorted()
        let changed = now.keys.filter { old[$0] != now[$0] }.sorted()
        return removed.map { LoomRowPinHeldChange(id: $0, held: false, away: false) }
            + changed.map { LoomRowPinHeldChange(id: $0, held: true, away: now[$0] == true) }
    }

    public static func report(_ changes: [LoomRowPinHeldChange], to runtime: LoomRustSession) -> Bool {
        guard !changes.isEmpty, runtime.hasHandler("rowPinHeld") else { return false }
        for change in changes { runtime.handle("rowPinHeld", [.string(change.id), .bool(change.held), .bool(change.away)]) }
        return true
    }
}

public typealias LoomRowPinList = (scroll: Element, rows: LoomPinRows)
public struct LoomRowPinScrollView: Equatable {
    public let offset, limit, height: CGFloat
    public let rows: LoomPinRows

    public init(scroll: Element, rows: LoomPinRows) {
        (offset, limit, height, self.rows) = (scroll.scrollOffset.y, scroll.maxScrollOffset, scroll.frame.height, rows)
    }
    public init(_ list: LoomRowPinList) { self.init(scroll: list.scroll, rows: list.rows) }
}

public struct LoomRowPinScrollChange: Equatable {
    public let starts: Bool
}

public struct LoomRowPinScrollState {
    public static let rest: TimeInterval = 0.2

    private var seen: LoomRowPinScrollView?
    public private(set) var moving = false

    public mutating func reset() { seen = nil }

    public mutating func moved(to now: LoomRowPinScrollView, handler: Bool) -> LoomRowPinScrollChange? {
        let old = seen
        seen = now
        guard let old, old.offset != now.offset, abs(old.limit - old.offset - now.limit + now.offset) > 0.01, handler,
              old.rows == now.rows || !now.rows.keepsRow(of: old.rows, from: old.offset, to: old.offset + old.height, movedBy: now.offset - old.offset) else { return nil }
        defer { moving = true }
        return LoomRowPinScrollChange(starts: !moving)
    }

    public mutating func rested() -> Bool {
        defer { moving = false }
        return moving
    }
}

public struct LoomRowPinRowCache {
    private var keys: (list: ObjectIdentifier, generation: Int, count: Int, rows: [Value: Int])?
    private var stale = false

    public mutating func reset() { stale = true }

    public mutating func rows(of scroll: Element, in runtime: LoomRustSession) -> LoomPinRows? {
        for list in runtime.lazyForEaches {
            guard let (owner, origin) = list.verticalListPlace, owner === scroll, list.offsetsLaidOut else { continue }
            let offsets = list.rowOffsets, heights = list.rowHeightList
            guard offsets.count == list.rowCount, heights.count == list.rowCount else { return nil }
            let id = ObjectIdentifier(list)
            if stale || keys?.list != id || keys?.generation != runtime.childGeneration || keys?.count != list.rowCount {
                let rows = Dictionary(runtime.rowKeys(list).enumerated().map { ($1, $0) }, uniquingKeysWith: { first, _ in first })
                keys = (id, runtime.childGeneration, list.rowCount, rows)
                stale = false
            }
            return LoomPinRows(offsets: offsets, heights: heights, origin: origin, indices: keys?.rows ?? [:])
        }
        return nil
    }
}

public typealias LoomRowPinEntry = (element: Element, spec: LoomRowPinSpec, top: CGFloat)

public struct LoomRowPinPlan {
    public static let parked: CGFloat = -100_000
    public static let hopDuration: Double = 0.35
    public static let hopThreshold: CGFloat = 0.25

    public static func collect(in root: Element, into entries: inout [LoomRowPinEntry]) {
        entries.removeAll(keepingCapacity: true)
        root.forEachInSubtree { element in
            if let spec = LoomRowPinSpec(element.style.rowPin) {
                entries.append((element, spec, element.rowPinTop))
            }
        }
    }

    public struct Item {
        public let spec: LoomRowPinSpec
        public let pin: LoomSpanPin
        public let leading: [LoomSpanPin]
        public let leaders: [Int]
    }

    public let items: [Item?]
    public let viewport: CGFloat

    public init(_ specs: [(spec: LoomRowPinSpec, height: CGFloat)], rows: LoomPinRows, viewport: CGFloat) {
        let pins = specs.map { $0.spec.pin(in: rows, height: $0.height, viewport: viewport) }
        items = specs.indices.map { index in
            guard let pin = pins[index] else { return nil }
            let spec = specs[index].spec
            let leaders = spec.level == 0 ? [] : specs.indices.filter { specs[$0].spec.level < spec.level && specs[$0].spec.edge == spec.edge && pins[$0] != nil }
            return Item(spec: spec, pin: pin, leading: leaders.compactMap { pins[$0] }, leaders: leaders)
        }
        self.viewport = viewport
    }

    public struct Placement {
        let pin: LoomPinPlacement
        public var top: CGFloat { pin.top }
        public var shift: CGFloat { pin.shift }
        public let leader: Int?
        public let heldAway: Bool?
    }

    public func placement(_ item: Item, at offset: CGFloat, scale: CGFloat, glide: [CGFloat]) -> Placement {
        let pin = item.pin.placement(offset, scale, viewport, item.leading)
        let held = pin.held || glide.contains { isHeld(item, at: offset + $0) }
        return Placement(pin: pin, leader: pin.leader < 0 ? nil : item.leaders[pin.leader], heldAway: held ? pin.away : nil)
    }

    public func placement(_ item: Item, at offset: CGFloat, scale: CGFloat, heldAlong path: [CGFloat], awayAt spot: CGFloat) -> Placement {
        let base = placement(item, at: offset, scale: scale, glide: [])
        if path.count == 1, path[0] == offset, spot == offset { return base }
        let held = path.contains { isHeld(item, at: $0) }
        return Placement(pin: base.pin, leader: base.leader, heldAway: held ? isAway(item, at: spot) : nil)
    }

    public func shift(_ placement: Placement, origin: CGFloat, own: CGFloat, rowTop: CGFloat) -> CGFloat { placement.shift + origin - own - rowTop }
    public func top(_ item: Item, at offset: CGFloat) -> CGFloat { item.pin.placement(offset, 1, viewport, item.leading).top }
    public func isAway(_ item: Item, at offset: CGFloat) -> Bool { item.pin.placement(offset, 1, viewport, item.leading).away }
    public func isHeld(_ item: Item, at offset: CGFloat) -> Bool { item.pin.placement(offset, 1, viewport, item.leading).held }

    public func glide(_ item: Item, times: [TimeInterval], offsets: [CGFloat], from offset: CGFloat) -> (times: [TimeInterval], values: [CGFloat]) {
        let kinks = item.leading.isEmpty ? item.pin.kinks : item.pin.kinks(below: item.leading)
        return LoomGlideFollow.keyframes(times: times, offsets: offsets, origin: offset, kinks: kinks, base: top(item, at: offset) - offset) { track in
            top(item, at: track) - track
        }
    }
}

public final class LoomRowPinState {
    public struct Placed {
        public weak var element: Element?
        public let shift, top: CGFloat
        public let resting: LoomSpanPin
        public let leader: String?
        let span: LoomPinSpan
    }

    public typealias Snapshot = (pins: [ObjectIdentifier: Placed], rows: LoomPinRows?, offset: CGFloat, viewport: CGFloat)
    public typealias Step = (element: Element, item: LoomRowPinPlan.Item, shift: CGFloat, hop: CGFloat?, moved: Bool)

    public private(set) var elements: [LoomRowPinEntry] = []
    public private(set) var placed: [ObjectIdentifier: Placed] = [:]
    public var rowCache = LoomRowPinRowCache(), window = LoomRowPinWindow(), heldState = LoomRowPinHeldState(), scrollState = LoomRowPinScrollState()
    public private(set) var before: Snapshot?
    package private(set) var hasDepartingPins = false

    public init() {}

    private var anchor: CGFloat = 0, snapped: CGFloat = 0
    private var drift: (top: CGFloat, layer: CGFloat) = (0, 0)

    package func present(_ reply: LoomRustReader?, pins: [UInt64: Element], apply: (Element, CGFloat, Bool) -> Void = { _, _, _ in }) -> CGFloat? {
        guard var reader = reply, reader.byte() == 1, let offset = reader.double(), let y = reader.double(), let count = reader.count() else { return nil }
        if offset == anchor { snapped = y }
        drift = (anchor - offset, snapped - y)
        for _ in 0..<count {
            guard let id = reader.integer(8), let shift = reader.double(), let fixed = reader.byte(), let element = pins[id] else { return nil }
            apply(element, shift, fixed != 0)
        }
        return y
    }

    public func shift(for element: Element, following: Bool) -> CGFloat? {
        guard following, element.style.rowPin != .null else { return nil }
        let id = ObjectIdentifier(element)
        return placed[id].map { $0.shift + ($0.span.content ? drift.layer : 0) } ?? LoomRowPinPlan.parked
    }

    package func projection(_ pins: [UInt64: Element], scale: CGFloat, scrolling: Bool = false, shift: (Element) -> CGFloat?) -> [Value] {
        let entries = pins.map { id, element -> Value in
            let span = placed[ObjectIdentifier(element)]?.span ?? LoomPinSpan()
            return .list([.int(Int(bitPattern: UInt(id))), .double(shift(element) ?? 0), .double(span.before), .double(span.after),
                          .bool(span.content), .bool(span.snapDifference), .bool(span.fractional)])
        }
        return [.string("scrollPins"), .double(anchor), .double(scale), .list(entries), .bool(scrolling)]
    }

    public func resetSource() { placed.removeAll(); rowCache.reset(); scrollState.reset() }

    public func collect(in root: Element) { LoomRowPinPlan.collect(in: root, into: &elements); prune() }
    package func collect(_ projected: [LoomRowPinEntry]) { elements = projected; prune() }
    private func prune() {
        let live = Set(elements.map { ObjectIdentifier($0.element) })
        placed = placed.filter { live.contains($0.key) && $0.value.element != nil }
    }

    public func hold(list: LoomRowPinList?) {
        if before == nil { before = (placed, list?.rows, list?.scroll.scrollOffset.y ?? 0, list?.scroll.frame.height ?? 0) }
    }

    public func updateWindow(rows: LoomPinRows, at offset: CGFloat, viewport: CGFloat, in runtime: LoomRustSession) -> Bool? {
        guard runtime.hasHandler("rowPinRows"), let near = window.moved(over: rows, at: offset, viewport: viewport) else { return nil }
        return runtime.handle("rowPinRows", [.int(near.lowerBound), .int(near.upperBound)])
    }

    public func place(scroll: Element, rows: LoomPinRows, scale: CGFloat, heldAlong path: [CGFloat], awayAt spot: CGFloat,
                      allowHop: Bool, keepDeparting: Bool = false, apply: (LoomRowPinPlan, Step) -> Void = { _, _ in }) -> (moved: Bool, changes: [LoomRowPinHeldChange]) {
        let offset = scroll.scrollOffset.y, origin = scroll.rowPinTop + scroll.frame.minY
        let previousDrift = drift
        (anchor, drift) = (offset, (0, 0))
        let plan = LoomRowPinPlan(elements.map { ($0.spec, $0.element.frame.height) }, rows: rows, viewport: scroll.frame.height)
        var now: [String: Bool] = [:], moved = false
        hasDepartingPins = false
        for (index, item) in plan.items.enumerated() {
            let (element, spec, own) = elements[index], id = ObjectIdentifier(element), previous = placed[id]
            guard let item else { continue }
            let placement = plan.placement(item, at: offset, scale: scale, heldAlong: path, awayAt: spot)
            if let away = placement.heldAway { now[spec.id] = away }
            else if keepDeparting, placement.top + item.pin.height <= offset, let away = heldState.floating[spec.id] {
                now[spec.id] = away
                hasDepartingPins = true
            }
            let shift = plan.shift(placement, origin: origin, own: own, rowTop: element.frame.minY)
            let top = placement.top - offset, leader = placement.leader.map { elements[$0].spec.id }
            placed[id] = Placed(element: element, shift: shift, top: top, resting: item.pin.placed(at: offset), leader: leader, span: placement.pin.span)
            let oldTop = previous.map { $0.top + ($0.span.content ? previousDrift.top : 0) } ?? top
            let changed = previous.map { $0.shift + ($0.span.content ? previousDrift.layer : 0) } != shift
            moved = moved || changed
            let hop = allowHop && before == nil && previous?.leader != nil && leader != nil && previous?.leader != leader && abs(oldTop - top) > LoomRowPinPlan.hopThreshold ? oldTop - top : nil
            apply(plan, (element, item, shift, hop, changed))
        }
        return (moved, heldState.update(now))
    }

    public func release(duration: Double, canAnimate: Bool) -> [(element: Element, progress: [CGFloat], values: [CGFloat])] {
        guard let old = before else { return [] }
        before = nil
        guard duration > 0, canAnimate else { return [] }
        return elements.compactMap { element, spec, _ in
            let id = ObjectIdentifier(element), known = old.pins[id]
            guard let end = placed[id],
                  let motion = end.resting.release(from: known?.resting, rows: old.rows, spec: spec, height: end.resting.height,
                                                   viewport: old.viewport, offset: old.offset, previousTop: known?.top, to: end.top) else { return nil }
            return (element, motion.progress, motion.values)
        }
    }
}

extension LoomSpanPin {
    public func release(from known: LoomSpanPin?, rows: LoomPinRows?, spec: LoomRowPinSpec, height: CGFloat, viewport: CGFloat, offset: CGFloat,
                        previousTop: CGFloat?, to endTop: CGFloat) -> (progress: [CGFloat], values: [CGFloat])? {
        guard let start = known ?? rows.flatMap({ spec.pin(in: $0, height: height, viewport: viewport) })?.placed(at: offset) else { return nil }
        return release(from: start, previousTop: previousTop, to: endTop)
    }

    public func release(from start: LoomSpanPin, previousTop: CGFloat?, to endTop: CGFloat) -> (progress: [CGFloat], values: [CGFloat])? {
        let from = previousTop ?? start.top(at: 0)
        if abs(endTop - top(at: 0)) > 0.01 || abs(from - start.top(at: 0)) > 0.01 {
            let distance = from - endTop
            return abs(distance) > 0.25 ? ([0, 1], [distance, 0]) : nil
        }
        let motion = Self.move(from: start, to: self)
        return motion.values.contains { abs($0) > 0.25 } ? motion : nil
    }

    public func placed(at offset: CGFloat) -> LoomSpanPin {
        LoomSpanPin(start: start - offset, end: end - offset, height: height, line: line)
    }

    public static func move(from old: LoomSpanPin, to new: LoomSpanPin) -> (progress: [CGFloat], values: [CGFloat]) {
        func blend(_ from: CGFloat, _ to: CGFloat, _ progress: CGFloat) -> CGFloat { from + (to - from) * progress }
        func top(_ progress: CGFloat) -> CGFloat {
            min(blend(old.end - old.height, new.end - new.height, progress), max(blend(old.start, new.start, progress), blend(old.line, new.line, progress)))
        }
        func crossing(_ from: CGFloat, _ to: CGFloat) -> CGFloat? {
            guard abs(from - to) > 0.0001 else { return nil }
            let progress = from / (from - to)
            return progress > 0 && progress < 1 ? progress : nil
        }
        let turns = [
            crossing(old.start - old.line, new.start - new.line),
            crossing(old.end - old.height - old.line, new.end - new.height - new.line),
            crossing(old.start - old.end + old.height, new.start - new.end + new.height),
        ].compactMap { $0 }.sorted()
        let progress = [0] + turns + [1]
        let rest = top(1)
        return (progress, progress.map { top($0) - rest })
    }
}

extension Element {
    public var rowPinTop: CGFloat {
        var y: CGFloat = 0
        var parent = self.parent
        while let next = parent {
            if !next.kind.isTransparent { y += next.frame.minY }
            parent = next.parent
        }
        return y
    }

    public var firstScrollDescendant: Element? {
        if kind == .scroll { return self }
        for child in children where hostsChosenAlternative(child) {
            if let scroll = child.firstScrollDescendant { return scroll }
        }
        return nil
    }

    public var verticalListPlace: (scroll: Element, top: CGFloat)? { layoutParent?.kind == .hlist ? nil : listPlace }

    package var listPlace: (scroll: Element, top: CGFloat)? {
        guard let list = layoutParent else { return nil }
        let across = list.kind == .hlist, leading = across ? list.style.logicalPadding.leading : list.style.padding.top
        var place = leading, node = list
        while true {
            place += across ? node.frame.minX : node.frame.minY
            guard let parent = node.layoutParent else { return nil }
            if parent.kind.isScroll {
                guard (parent.kind == .hscroll) == across, !parent.isPager, !across || parent.rightToLeft == list.rightToLeft else { return nil }
                return (parent, parent.startsAtRight ? parent.frame.width + 2 * leading - list.frame.width - place : place)
            }
            node = parent
        }
    }

    package var startsAtRight: Bool { kind == .hscroll && rightToLeft }
}
