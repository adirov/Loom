import CLoomBridge
import Foundation
import LoomBridge

public struct LoomNavShape: Hashable {
    public enum Kind: UInt8 { case circle, box }

    public static let coordinateLimit: Float = 1e6
    public static let sizeLimit: Float = 1e5

    public let kind: Kind
    public let x: Float
    public let z: Float
    public let halfWidth: Float
    public let halfDepth: Float
    public let degrees: Float
    let cosine: Float
    let sine: Float

    public init?(circleX x: Float, z: Float, radius: Float) {
        guard Self.valid(x, z), radius.isFinite, radius > 0, radius <= Self.sizeLimit else { return nil }
        kind = .circle
        self.x = x
        self.z = z
        halfWidth = radius
        halfDepth = radius
        degrees = 0
        cosine = 1
        sine = 0
    }

    public init?(boxX x: Float, z: Float, width: Float, depth: Float, degrees turn: Float = 0) {
        guard Self.valid(x, z), width.isFinite, depth.isFinite, width > 0, depth > 0, width <= 2 * Self.sizeLimit, depth <= 2 * Self.sizeLimit,
              turn.isFinite, abs(turn) <= 1e6 else { return nil }
        var angle = turn.truncatingRemainder(dividingBy: 360)
        if angle < 0 { angle += 360 }
        kind = .box
        self.x = x
        self.z = z
        halfWidth = width * 0.5
        halfDepth = depth * 0.5
        degrees = angle
        switch angle {
        case 0: (cosine, sine) = (1, 0)
        case 90: (cosine, sine) = (0, 1)
        case 180: (cosine, sine) = (-1, 0)
        case 270: (cosine, sine) = (0, -1)
        default:
            let radians = Double(angle) * .pi / 180
            (cosine, sine) = (Float(cos(radians)), Float(sin(radians)))
        }
    }

    static func valid(_ x: Float, _ z: Float) -> Bool {
        x.isFinite && z.isFinite && abs(x) <= coordinateLimit && abs(z) <= coordinateLimit
    }

    public static func == (a: LoomNavShape, b: LoomNavShape) -> Bool {
        a.kind == b.kind && a.x == b.x && a.z == b.z && a.halfWidth == b.halfWidth && a.halfDepth == b.halfDepth && a.degrees == b.degrees
    }

    public func hash(into hasher: inout Hasher) {
        hasher.combine(kind)
        hasher.combine(x)
        hasher.combine(z)
        hasher.combine(halfWidth)
        hasher.combine(halfDepth)
        hasher.combine(degrees)
    }

    @inline(__always)
    public func distance(x px: Float, z pz: Float) -> Float {
        let dx = px - x, dz = pz - z
        if kind == .circle { return (dx * dx + dz * dz).squareRoot() - halfWidth }
        let lx = abs(dx * cosine - dz * sine) - halfWidth
        let lz = abs(dx * sine + dz * cosine) - halfDepth
        let ox = max(lx, 0), oz = max(lz, 0)
        return (ox * ox + oz * oz).squareRoot() + min(max(lx, lz), 0)
    }
}

public struct LoomNavPath: Equatable {
    public var points: [SIMD2<Float>]
    public var reached: Bool
}

struct LoomNavCellRect: Equatable {
    var i0: Int, j0: Int, i1: Int, j1: Int
    var isEmpty: Bool { i0 > i1 || j0 > j1 }
}

public final class LoomNavGrid {
    public static let radiusCells: Float = 4

    public let originX: Float
    public let originZ: Float
    public let sizeX: Float
    public let sizeZ: Float
    public let cell: Float
    public let columns: Int
    public let rows: Int
    public let shapeCellBudget: Int
    private let object: LoomBridgeObject

    public private(set) var ignoredShapes = 0
    public private(set) var version = 0
    public private(set) var lastUpdatedCells = 0
    public private(set) var lastExpanded = 0
    public private(set) var work = 0

    public init?(originX: Float, originZ: Float, sizeX: Float, sizeZ: Float, cell: Float, maxCells: Int = 1 << 20, shapeCellBudget: Int? = nil) {
        guard maxCells > 0 else { return nil }
        let budget = max(0, shapeCellBudget ?? min(maxCells, .max / 16) * 16)
        let wanted = LoomNavFrame(origin_x: originX, origin_z: originZ, size_x: sizeX, size_z: sizeZ, cell: cell,
                                  max_cells: Int64(maxCells), shape_cells: Int64(budget), columns: 0, rows: 0, state: 0)
        guard let object = try? LoomBridgeObject(loom_nav_grid_new(wanted)) else { return nil }
        let frame = object.use { loom_nav_grid_frame($0) }
        guard frame.state == LOOM_BRIDGE_DONE else { return nil }
        self.object = object
        self.originX = originX
        self.originZ = originZ
        self.sizeX = sizeX
        self.sizeZ = sizeZ
        self.cell = cell
        columns = Int(frame.columns)
        rows = Int(frame.rows)
        self.shapeCellBudget = budget
    }

    public var cellCount: Int { columns * rows }
    public var maxRadius: Float { cell * Self.radiusCells }
    var cap: Float { maxRadius + cell }

    public var blocked: [LoomNavShape] { shapes(open: false) }
    public var open: [LoomNavShape] { shapes(open: true) }

    public var clearance: [Float] {
        var clearance = [Float](repeating: 0, count: cellCount)
        _ = object.use { loom_nav_grid_clearances($0, &clearance, clearance.count) }
        return clearance
    }

    func centerX(_ i: Int) -> Float { originX + (Float(i) + 0.5) * (sizeX < cell * 0.5 ? sizeX : cell) }

    func centerZ(_ j: Int) -> Float { originZ + (Float(j) + 0.5) * (sizeZ < cell * 0.5 ? sizeZ : cell) }

    public func clamp(_ p: SIMD2<Float>) -> SIMD2<Float> {
        SIMD2(min(max(p.x, originX), originX + sizeX), min(max(p.y, originZ), originZ + sizeZ))
    }

    func cells(minX: Float, maxX: Float, minZ: Float, maxZ: Float) -> LoomNavCellRect {
        let corners = LoomNavSegment(from_x: minX, from_z: minZ, to_x: maxX, to_z: maxZ, radius: 0)
        var cells: [Int32] = [1, 1, 0, 0]
        _ = object.use { loom_nav_grid_cells($0, corners, &cells, cells.count) }
        return LoomNavCellRect(i0: Int(cells[0]), j0: Int(cells[1]), i1: Int(cells[2]), j1: Int(cells[3]))
    }

    public func clearance(at p: SIMD2<Float>) -> Float {
        ask { loom_nav_grid_clearance($0, p.x, p.y) }.x
    }

    @discardableResult
    public func update(blocked: [LoomNavShape], open: [LoomNavShape]) -> Int {
        var numbers: [Float] = []
        numbers.reserveCapacity((blocked.count + open.count) * 6)
        for shapes in [blocked, open] {
            for shape in shapes {
                numbers.append(Float(shape.kind.rawValue))
                numbers.append(shape.x)
                numbers.append(shape.z)
                numbers.append(shape.halfWidth)
                numbers.append(shape.halfDepth)
                numbers.append(shape.degrees)
            }
        }
        let answer = ask { loom_nav_grid_update($0, numbers, numbers.count, blocked.count) }
        guard answer.state == LOOM_BRIDGE_DONE else { return 0 }
        version = Int(answer.version)
        ignoredShapes = Int(answer.ignored)
        lastUpdatedCells = Int(answer.updated)
        return lastUpdatedCells
    }

    public func path(from: SIMD2<Float>, to: SIMD2<Float>, radius: Float, maxExpanded: Int = 20_000, smoothingWork: Int = 50_000) -> LoomNavPath? {
        let answer = ask { loom_nav_grid_path($0, Self.segment(from, to, radius), Int64(maxExpanded), Int64(smoothingWork)) }
        guard answer.state == LOOM_BRIDGE_DONE else { return nil }
        let start = SIMD2(answer.x, answer.z), end = SIMD2(answer.to_x, answer.to_z)
        guard answer.count > 2 else { return LoomNavPath(points: answer.count == 1 ? [start] : [start, end], reached: answer.is_true) }
        var numbers = [Float](repeating: 0, count: answer.count * 2)
        guard object.use({ loom_nav_grid_points($0, &numbers, numbers.count) }) == LOOM_BRIDGE_DONE else { return nil }
        let points = stride(from: 0, to: numbers.count, by: 2).map { SIMD2(numbers[$0], numbers[$0 + 1]) }
        return LoomNavPath(points: points, reached: answer.is_true)
    }

    public func reachable(from: SIMD2<Float>, to: SIMD2<Float>, radius: Float) -> Bool {
        ask { loom_nav_grid_reachable($0, Self.segment(from, to, radius)) }.is_true
    }

    public func nearestFree(_ point: SIMD2<Float>, radius: Float) -> SIMD2<Float>? {
        let answer = ask { loom_nav_grid_nearest_free($0, point.x, point.y, radius) }
        return answer.is_true ? SIMD2(answer.x, answer.z) : nil
    }

    func segmentClear(_ a: SIMD2<Float>, _ b: SIMD2<Float>, _ r: Float, _ fa: Float, _ fb: Float) -> Bool {
        ask { loom_nav_grid_is_clear($0, Self.segment(a, b, r), fa, fb) }.is_true
    }

    private static func segment(_ a: SIMD2<Float>, _ b: SIMD2<Float>, _ radius: Float) -> LoomNavSegment {
        LoomNavSegment(from_x: a.x, from_z: a.y, to_x: b.x, to_z: b.y, radius: radius)
    }

    private func ask(_ call: (UInt64) -> LoomNavAnswer) -> LoomNavAnswer {
        let answer = object.use(call)
        if answer.state != LOOM_BRIDGE_FAILED {
            work = Int(answer.work)
            lastExpanded = Int(answer.expanded)
        }
        return answer
    }

    private func shapes(open: Bool) -> [LoomNavShape] {
        guard let numbers = try? object.use({ try loom_nav_grid_shapes($0, open).numbers() }).map(Float.init(bitPattern:)) else { return [] }
        return stride(from: 0, to: numbers.count - 5, by: 6).compactMap { at in
            let x = numbers[at + 1], z = numbers[at + 2], halfWidth = numbers[at + 3]
            if numbers[at] == 0 { return LoomNavShape(circleX: x, z: z, radius: halfWidth) }
            return LoomNavShape(boxX: x, z: z, width: halfWidth * 2, depth: numbers[at + 4] * 2, degrees: numbers[at + 5])
        }
    }
}
