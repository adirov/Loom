import CLoomBridge
import Foundation

public struct PieChartCount: Equatable {
    public var value: Int
    public var time: CGFloat
}

public struct PieChartModel<Color: Equatable, Badge: Equatable, Particle: Equatable>: Equatable {
    public typealias Count = PieChartCount

    public struct Item: Equatable {
        public var id: String
        public var count: Int
        public var color: Color
        public var badge: Badge?
        public var particle: Particle?

        public init(id: String, count: Int, color: Color, badge: Badge? = nil, particle: Particle? = nil) {
            self.id = id
            self.count = count
            self.color = color
            self.badge = badge
            self.particle = particle
        }
    }

    public var items: [Item]
    public var text = ""
    public var stroke: Color?
    public var strokeWidth: CGFloat = 1
    public var textColor: Color?
    public var labelColor: Color?
    public var tooltipTint: Color?
    public var dark = false
    public var particleScale: CGFloat = 2

    public init(items: [Item] = []) { self.items = items }

    public init(style: ElementStyle, dark: Bool = false, particleScale: CGFloat = 2,
                color: (ColorRef?, String) -> Color, badge: (Value) -> Badge?, particle: (String) -> Particle?) {
        items = Self.items(style.steps, color: { color($0, "accent") }, badge: badge, particle: particle)
        text = style.text
        stroke = color(style.borderColor, "background")
        strokeWidth = style.lineWidth ?? 1
        textColor = color(style.foreground, "text")
        labelColor = color(style.tint, "white")
        tooltipTint = color(PieChartBubble.tint, "card")
        self.dark = dark
        self.particleScale = particleScale
    }

    public static func items(_ value: Value, color: (ColorRef?) -> Color, badge: (Value) -> Badge?, particle: (String) -> Particle?) -> [Item] {
        (value.asList ?? []).enumerated().compactMap { index, entry in
            guard case let .record(fields) = entry else { return nil }
            let count = fields["count"]?.asDouble.map { $0.isFinite ? Int(max(0, min(9.2e18, $0))) : 0 } ?? 0
            return Item(id: fields["id"].map(\.text) ?? String(index), count: count, color: color(fields["color"].flatMap { ColorRef($0) }),
                        badge: fields["badge"].flatMap(badge), particle: fields["particle"]?.asString.flatMap { $0.isEmpty ? nil : particle($0) })
        }
    }

    public func shown(_ item: Item, counting: [String: Count]) -> Int {
        counting[item.id]?.value ?? item.count
    }

    public func counts(from previous: Self, counting: [String: Count]) -> [String: Count] {
        var updated = counting
        let old = Dictionary(previous.items.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        for item in items {
            if let prev = old[item.id] {
                guard prev != item else { continue }
                updated[item.id] = Count(value: updated[item.id]?.value ?? prev.count, time: 0)
            } else {
                updated[item.id] = Count(value: 0, time: 0)
            }
        }
        if previous.items.isEmpty, !items.isEmpty {
            let average = items.reduce(0) { $0 + CGFloat($1.count) } / CGFloat(items.count)
            let mean = Int(min(9.2e18, average))
            for item in items { updated[item.id] = Count(value: mean, time: 0) }
        }
        let valid = Set(items.map { $0.id })
        return updated.filter { valid.contains($0.key) }
    }

    public func stepCount(_ counting: inout [String: Count]) { _ = stepCount(&counting, times: 1) }

    fileprivate func stepCount(_ counting: inout [String: Count], times: Int) -> Int {
        let targets = Dictionary(items.map { ($0.id, $0.count) }, uniquingKeysWith: { a, _ in a })
        let known = counting.compactMap { id, count in targets[id].map { (id, LoomPieCount(value: Int64(count.value), target: Int64($0), time: count.time, landed: 0)) } }
        var rows = known.map { $0.1 }
        precondition(loom_charts_pie_counts(&rows, rows.count, Int64(times)) == LOOM_BRIDGE_DONE, "a count left the numbers")
        for ((id, _), row) in zip(known, rows) { counting[id] = row.landed > 0 ? nil : Count(value: Int(row.value), time: row.time) }
        return rows.reduce(0) { max($0, Int($1.landed)) }
    }
}

public struct PieChartSector: Equatable {
    public let index: Int
    public let count: Int
    public let start: CGFloat
    public let end: CGFloat
    public let radius: CGFloat

    public var middle: CGFloat { (start + end) / 2 }
}

public struct PieChartCountUp {
    public static let rate = 60.0

    public private(set) var counts: [String: PieChartCount] = [:]
    public private(set) var steps = 0
    private var start = 0.0

    public var isRunning: Bool { !counts.isEmpty }

    public mutating func cancel() { counts = [:] }

    public mutating func begin<Color, Badge, Particle>(_ model: PieChartModel<Color, Badge, Particle>, from previous: PieChartModel<Color, Badge, Particle>, at time: Double) {
        counts = model.counts(from: previous, counting: counts)
        guard isRunning else { return }
        start = time
        steps = 1
        model.stepCount(&counts)
    }

    public mutating func advance<Color, Badge, Particle>(_ model: PieChartModel<Color, Badge, Particle>, to time: Double) -> Bool {
        guard isRunning else { return false }
        let raw = ((time - start) * Self.rate + 0.0001).rounded(.down)
        guard raw.isFinite else { return false }
        let due = 1 + Int(max(0, min(Double(Int.max - 2), raw)))
        guard due > steps else { return false }
        let landed = model.stepCount(&counts, times: due - steps)
        steps = isRunning ? due : steps + landed
        return true
    }
}

public struct PieChartHover {
    public private(set) var ids: [String] = []
    public private(set) var frames = 1
    private var selection: [Double] = []
    private var shrinks: [Double] = []
    private var start = 0.0

    public func frame(at time: Double) -> Int {
        guard frames > 1 else { return 0 }
        let raw = ((time - start) * LoomPieChartSimulation.hoverRate + 0.0001).rounded(.down)
        guard raw.isFinite else { return raw > 0 ? frames - 1 : 0 }
        return Int(max(0, min(Double(frames - 1), raw)))
    }

    public func isRunning(at time: Double) -> Bool {
        frames > 1 && time < start + Double(frames - 1) / LoomPieChartSimulation.hoverRate
    }

    public func shrink(_ index: Int, frame: Int) -> CGFloat { index < ids.count ? CGFloat(shrinks[frame * ids.count + index]) : 0 }

    public mutating func retarget(_ ids: [String], selected: String?, at time: Double) {
        let row = frame(at: time) * self.ids.count
        let previous = Dictionary(self.ids.enumerated().map { ($0.element, row + $0.offset) }, uniquingKeysWith: { a, _ in a })
        let result = LoomPieChartSimulation.simulate(ids.map { previous[$0].map { selection[$0] } ?? 0 }, ids.map { previous[$0].map { shrinks[$0] } ?? 0 },
                                                     selected: selected.flatMap { ids.firstIndex(of: $0) })
        self.ids = ids
        (selection, shrinks, frames) = (result.selection, result.radius, result.count)
        start = time
    }

    public mutating func finish(at time: Double) { start = time - Double(frames) / LoomPieChartSimulation.hoverRate }
}

public struct PieChartLayout {
    public let size: CGSize
    public let strokeWidth: CGFloat

    public static let side: CGFloat = 200
    public let center = CGPoint(x: 100, y: 100)
    public var chartFrame: CGRect { CGRect(x: size.width / 2 - 100, y: size.height / 2 - 100, width: Self.side, height: Self.side) }
    public var innerRadius: CGFloat { min(size.width, size.height) / 5 }
    public var baseRadius: CGFloat { min(size.width, size.height) / 2 - strokeWidth - 8 }
    private var frame: LoomPieFrame { LoomPieFrame(width: size.width, height: size.height, stroke: strokeWidth) }

    public func radius(shrink: CGFloat, visibleCount: Int) -> CGFloat {
        var sectors = (0..<max(1, visibleCount)).map { PieChartSector(index: $0, count: 1, start: 0, end: 0, radius: shrink) }
        _ = lay(&sectors)
        return sectors[0].radius
    }

    public func sectors<Color, Badge, Particle>(_ model: PieChartModel<Color, Badge, Particle>, counting: [String: PieChartCount], shrink: (Int) -> CGFloat) -> (sectors: [PieChartSector], total: CGFloat) {
        let counts = model.items.map { model.shown($0, counting: counting) }
        var sectors = counts.indices.map { PieChartSector(index: $0, count: counts[$0], start: 0, end: 0, radius: shrink($0)) }
        let total = lay(&sectors)
        return (sectors, total)
    }

    private func lay(_ sectors: inout [PieChartSector]) -> CGFloat {
        let shown = loom_charts_pie_sectors(frame, &sectors, sectors.count)
        sectors.removeLast(sectors.count - shown.count)
        return shown.total
    }

    public var totalLimit: CGFloat { innerRadius * 2 }

    public func totalFrame(_ total: CGSize) -> CGRect {
        CGRect(x: ((size.width - total.width) / 2).rounded(), y: ((size.height - total.height) / 2).rounded(), width: total.width, height: total.height)
    }

    public func percentage(_ count: Int, total: CGFloat) -> String? {
        let fraction = CGFloat(count) / total
        return fraction >= 0.04 && fraction != 1 ? "\(Int(CGFloat(count) * 100 / total))%" : nil
    }

    public func label(_ middle: CGFloat, _ r: CGFloat) -> (CGFloat, CGPoint) {
        let label = loom_charts_pie_label(middle, r)
        return (label.size, CGPoint(x: label.x, y: label.y))
    }

    public func sector(at point: CGPoint, in sectors: [PieChartSector]) -> PieChartSector? {
        let index = loom_charts_pie_hit(frame, point.x, point.y, sectors, sectors.count)
        return index < 0 ? nil : sectors[index]
    }

    public func tooltipOrigin(_ sector: PieChartSector) -> CGPoint {
        let origin = loom_charts_pie_tooltip(frame, sector.middle)
        return CGPoint(x: origin.x, y: origin.y)
    }
}

public enum PieChartShade {
    public static let brightness = 0.96
    public static let stops: [(place: Double, amount: Double)] = [(0.5, 1), (0.65, 0), (0.75, 0), (0.85, 0), (1, 1)]

    public static func amount(at place: Double) -> Double {
        guard let next = stops.firstIndex(where: { $0.place >= place }), next > 0 else { return 1 }
        let from = stops[next - 1], to = stops[next]
        return from.amount + (to.amount - from.amount) * (place - from.place) / (to.place - from.place)
    }
}

public enum PieChartParticles {
    public struct Life {
        public let velocity: CGFloat
        public let alpha: Float
        public let scale: CGFloat
        public var duration: TimeInterval { TimeInterval((110 - start) / velocity) }
        public var start: CGFloat { 0.4 * 105 }
    }

    public struct Track {
        public let direction: CGPoint
        public let cycle: [Life]
        public let total: TimeInterval

        init(direction: CGPoint, cycle: [Life]) {
            self.direction = direction
            self.cycle = cycle
            total = cycle.reduce(0) { $0 + $1.duration }
        }

        public func at(_ time: TimeInterval) -> (life: Life, distance: CGFloat) {
            var left = time.truncatingRemainder(dividingBy: total)
            if left < 0 { left += total }
            for life in cycle {
                if left < life.duration { return (life, life.start + life.velocity * CGFloat(left)) }
                left -= life.duration
            }
            return (cycle[0], cycle[0].start)
        }

        public func point(_ offset: CGFloat) -> CGPoint {
            CGPoint(x: 100 + direction.x * offset, y: 100 + direction.y * offset)
        }

        public func frames(_ body: (Life, CGPoint, CGPoint, Double, Double) -> Void) -> TimeInterval {
            var t: TimeInterval = 0
            for life in cycle {
                body(life, point(life.start), point(110), t / total, (t + life.duration) / total)
                t += life.duration
            }
            return total
        }
    }

    public static let count = 24
    public static let instances = 8
    public static let lives = 8
    public static let delay: TimeInterval = 0.37
    public static let lead: TimeInterval = 997

    public static let tracks: [Track] = {
        var cycles = [Life](repeating: Life(velocity: 1, alpha: 0, scale: 0), count: count / instances * lives)
        _ = loom_charts_pie_lives(&cycles, cycles.count)
        return (0..<count / instances).map { i in
            let angle = CGFloat(i) / CGFloat(count) * .pi * 2
            return Track(direction: CGPoint(x: cos(angle), y: sin(angle)), cycle: Array(cycles[(i * lives)..<((i + 1) * lives)]))
        }
    }()
}
