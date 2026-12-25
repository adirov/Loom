import Foundation
import LoomCore
import LoomSIMD

struct RasterSpot3D {
    var triangle: UInt32
    var x: Int32
    var y: Int32
    var spread: Float = 0
}

struct RasterMark3D {
    let owner: UInt32
    let column: UInt16
    let line: UInt8
    let material: Int32
    let place: Int32
}

struct RasterBlocks3D {
    private struct Block {
        var stamp: Int32 = 0
        var owner: UInt32 = 0
        var next: Int32 = -1
        var color = SIMD3<Float>.zero
    }

    private var table: [Block] = []
    private var more: [Block] = []
    private var columns = 0
    private var stamp: Int32 = 0

    var bytes: Int { (table.capacity + more.capacity) * MemoryLayout<Block>.stride }

    mutating func enter(width: Int) {
        if table.count != width * RasterLane3D.bandHeight || stamp == .max { (table, stamp) = (Array(repeating: Block(), count: width * RasterLane3D.bandHeight), 0) }
        columns = width
        stamp += 1
        more.removeAll(keepingCapacity: true)
    }

    func color(_ owner: UInt32, column: Int, line: Int) -> SIMD3<Float>? {
        let first = table[line * columns + column]
        guard first.stamp == stamp else { return nil }
        if first.owner == owner { return first.color }
        var next = first.next
        while next >= 0 {
            let block = more[Int(next)]
            if block.owner == owner { return block.color }
            next = block.next
        }
        return nil
    }

    mutating func keep(_ color: SIMD3<Float>, _ owner: UInt32, column: Int, line: Int) {
        let at = line * columns + column, old = table[at]
        var next: Int32 = -1
        if old.stamp == stamp {
            next = Int32(more.count)
            more.append(old)
        }
        table[at] = Block(stamp: stamp, owner: owner, next: next, color: color)
    }
}

final class RasterMaterialLane3D {
    private struct Plan {
        let step: Int
        let isShared: Bool
    }

    private unowned let shared: RasterMaterialPoints3D
    private var plans: [Plan] = []
    private var blocks = RasterBlocks3D()
    private var cells: [UInt64: Int32] = [:]
    private var loose: [Int: Int32] = [:]
    private var last = (triangle: UInt32.max, owner: UInt32.max)

    var bytes: Int { blocks.bytes + cells.capacity * (MemoryLayout<UInt64>.stride + MemoryLayout<Int32>.stride) }

    init(_ shared: RasterMaterialPoints3D) { self.shared = shared }

    func collect(_ frame: RasterFrame3D, _ ids: [SIMD4<UInt32>], _ columns: Range<Int>, top: Int, bottom: Int) -> RasterBandPoints3D {
        var band = RasterBandPoints3D(materials: frame.materials.count)
        begin(frame)
        if !cells.isEmpty { cells.removeAll(keepingCapacity: true) }
        if !loose.isEmpty { loose.removeAll(keepingCapacity: true) }
        let least = plans.map(\.step).min() ?? 1
        for y in top..<bottom {
            var before = SIMD4<UInt32>.zero
            for x in columns {
                let found = ids[(y - top) * frame.width + x]
                if found == before, x % least > 0 || found == .zero { continue }
                before = found
                for i in 0..<4 where found[i] > 0 && (i == 0 || found[i] != found[i - 1]) {
                    let triangle = found[i] - 1, t = frame.triangles[Int(triangle)], index = frame.surfaces[Int(t.surface)].shader
                    guard frame.isShaded(Int(triangle)) else { continue }
                    let step = plans[index].step, owner = owner(frame, triangle, index), column = x / step, line = (y - top) / step
                    guard blocks.color(owner, column: column, line: line) == nil else { continue }
                    let place = add(frame, ids, triangle, owner, index, x: x, y: y, top: top, &band.points[index])
                    blocks.keep(.zero, owner, column: column, line: line)
                    band.marks.append(RasterMark3D(owner: owner, column: UInt16(column), line: UInt8(line), material: Int32(index), place: place))
                }
            }
        }
        return band
    }

    private func add(_ frame: RasterFrame3D, _ ids: [SIMD4<UInt32>], _ triangle: UInt32, _ owner: UInt32, _ index: Int, x: Int, y: Int, top: Int, _ points: inout [RasterSpot3D]) -> Int32 {
        let material = frame.materials[index], step = material.step, column = x / step, line = (y - top) / step
        let middle = SIMD2(column * step + step / 2, top + line * step + step / 2)
        let held = step == 1 ? triangle : self.middle(frame, ids, owner, index, middle, top: top)
        let point = held.map { RasterSpot3D(triangle: $0, x: Int32(middle.x), y: Int32(middle.y)) } ?? RasterSpot3D(triangle: triangle, x: Int32(x), y: Int32(y))
        guard material.joins else {
            points.append(point)
            return Int32(points.count - 1)
        }
        guard let held else {
            let next = loose[index] ?? 0
            loose[index] = next % 4 == 0 ? Int32(points.count + 1) : next + 1
            guard next % 4 > 0 else {
                points += repeatElement(point, count: 4)
                return Int32(points.count - 4)
            }
            points[Int(next)] = point
            return next
        }
        let key = UInt64(held) << 32 | UInt64(column / 2) << 8 | UInt64(line / 2), lane = column % 2 + line % 2 * 2
        if let cell = cells[key] { return cell + Int32(lane) }
        let cell = Int32(points.count)
        for i in 0..<4 {
            points.append(RasterSpot3D(triangle: held, x: point.x + Int32((i % 2 - column % 2) * step), y: point.y + Int32((i / 2 - line % 2) * step), spread: 1 / Float(step)))
        }
        cells[key] = cell
        return cell + Int32(lane)
    }

    private func middle(_ frame: RasterFrame3D, _ ids: [SIMD4<UInt32>], _ owner: UInt32, _ index: Int, _ middle: SIMD2<Int>, top: Int) -> UInt32? {
        guard middle.x < frame.width, middle.y < frame.height else { return nil }
        let found = ids[(middle.y - top) * frame.width + middle.x]
        for i in 0..<4 where found[i] > 0 && (i == 0 || found[i] != found[i - 1]) {
            let triangle = found[i] - 1
            if frame.surfaces[Int(frame.triangles[Int(triangle)].surface)].shader == index, self.owner(frame, triangle, index) == owner { return triangle }
        }
        return nil
    }

    private func begin(_ frame: RasterFrame3D) {
        blocks.enter(width: frame.width)
        last = (.max, .max)
        plans = frame.materials.map { Plan(step: $0.step, isShared: $0.step.trailingZeroBitCount >= $0.shared) }
    }

    func enter(_ frame: RasterFrame3D, _ band: Int) {
        begin(frame)
        shared.each(band) { blocks.keep($1, $0.owner, column: Int($0.column), line: Int($0.line)) }
    }

    func colors(_ frame: RasterFrame3D, _ triangle: UInt32, _ index: Int, x: Int, y: Int, _ seen: SIMDMask<SIMD4<Int32>>) -> RasterQuad3D {
        let step = plans[index].step, line = y % RasterLane3D.bandHeight / step, owner = owner(frame, triangle, index)
        var colors = RasterQuad3D(F4.zero)
        for i in 0..<4 where seen[i] {
            guard let color = blocks.color(owner, column: (x + i) / step, line: line) else { continue }
            (colors.x[i], colors.y[i], colors.z[i]) = (color.x, color.y, color.z)
        }
        return colors
    }

    private func owner(_ frame: RasterFrame3D, _ triangle: UInt32, _ index: Int) -> UInt32 {
        let plan = plans[index]
        guard plan.step > 1 else { return triangle }
        if plan.isShared { return .max - UInt32(index) }
        if last.triangle != triangle { last = (triangle, Self.owner(frame, triangle)) }
        return last.owner
    }

    private static func owner(_ frame: RasterFrame3D, _ triangle: UInt32) -> UInt32 {
        guard triangle > 0 else { return triangle }
        let a = frame.triangles[Int(triangle)], b = frame.triangles[Int(triangle) - 1]
        guard a.surface == b.surface else { return triangle }
        func meets(_ corner: Int32) -> Int { corner == b.a || corner == b.b || corner == b.c ? 1 : 0 }
        guard meets(a.a) + meets(a.b) + meets(a.c) == 2 else { return triangle }
        let normal = frame.vertices[Int(a.a)].normal
        func agrees(_ corner: Int32) -> Bool { frame.vertices[Int(corner)].normal == normal }
        return agrees(a.b) && agrees(a.c) && agrees(b.a) && agrees(b.b) && agrees(b.c) ? triangle - 1 : triangle
    }
}

struct RasterBandPoints3D {
    var points: [[RasterSpot3D]]
    var marks: [RasterMark3D] = []

    init(materials: Int) { points = Array(repeating: [], count: materials) }
}

final class RasterMaterialPoints3D {
    private struct Slot {
        let program: LoomShaderProgram
        var hosted: SceneMaterialRunner3D?
        var own: [RasterMachineRunner3D] = []
    }

    private struct Job {
        let material: Int
        let points: ArraySlice<RasterSpot3D>
        let hosted: SceneMaterialRunner3D?
    }

    private final class Results {
        private let lock = NSLock()
        private var next = 0
        private(set) var colors: [[SIMD3<Float>]]

        init(_ count: Int) { colors = Array(repeating: [], count: count) }

        func take() -> Int? {
            lock.lock()
            defer { lock.unlock() }
            guard next < colors.count else { return nil }
            next += 1
            return next - 1
        }

        func put(_ made: [SIMD3<Float>], _ index: Int) {
            lock.lock()
            defer { lock.unlock() }
            colors[index] = made
        }
    }

    static let jobSize = 256

    var provider: ((LoomShaderProgram) -> SceneMaterialRunner3D?)? {
        didSet {
            bound = [:]
            for i in slots.indices { slots[i].hosted = provider?(slots[i].program) }
        }
    }
    private var slots: [Slot] = []
    private var bound: [ObjectIdentifier: (inputs: RasterMaterialInputs3D, slot: Int, stamp: Int, runner: SceneMaterialRunner3D?)] = [:]
    private var lanes: [RasterMaterialLane3D] = []
    private var bands: [Int: (marks: [RasterMark3D], first: [Int])] = [:]
    private var colors: [[SIMD3<Float>]] = []
    private(set) var runs = 0

    var bytes: Int { slots.reduce(0) { $0 + $1.own.reduce(0) { $0 + $1.bytes } } + colors.reduce(0) { $0 + $1.capacity * MemoryLayout<SIMD3<Float>>.stride } + lanes.reduce(0) { $0 + $1.bytes } }

    func add(_ program: LoomShaderProgram) { slots.append(Slot(program: program, hosted: provider?(program))) }

    func isHosted(_ slot: Int) -> Bool { slots[slot].hosted != nil }

    func dropInputs() {
        bound = [:]
        for slot in slots { slot.own.forEach { $0.drop() } }
    }

    func begin() { runs = 0 }

    func lanes(_ count: Int) -> [RasterMaterialLane3D] {
        while lanes.count < count { lanes.append(RasterMaterialLane3D(self)) }
        return Array(lanes.prefix(count))
    }

    func each(_ band: Int, _ body: (RasterMark3D, SIMD3<Float>) -> Void) {
        guard let (marks, first) = bands[band] else { return }
        for mark in marks {
            let place = Int(mark.place)
            body(mark, colors[first[Int(mark.material)] + place / Self.jobSize][place % Self.jobSize])
        }
    }

    func shade(_ frame: RasterFrame3D, _ found: [(band: Int, seen: RasterBandPoints3D)], lanes: Int) {
        (bands, colors) = ([:], [])
        let shown = Set(frame.materials.lazy.filter { $0.inputs != nil }.map(\.node))
        bound = bound.filter { shown.contains($0.key) }
        var jobs: [Job] = [], work = 0.0
        for (band, seen) in found {
            var first: [Int] = []
            for (index, points) in seen.points.enumerated() {
                first.append(jobs.count)
                guard !points.isEmpty else { continue }
                let hosted = prepare(frame.materials[index], lanes)
                runs += points.count
                work += frame.materials[index].cost * Double(points.count)
                for from in stride(from: 0, to: points.count, by: Self.jobSize) {
                    jobs.append(Job(material: index, points: points[from..<min(points.count, from + Self.jobSize)], hosted: hosted))
                }
            }
            bands[band] = (seen.marks, first)
        }
        guard !jobs.isEmpty else { return }
        let results = Results(jobs.count), slots = slots, settings = frame.materials.map(\.settings)
        func run(_ lane: Int) {
            var batch = SceneMaterialBatch3D()
            while let next = results.take() {
                let job = jobs[next], material = frame.materials[job.material], slot = slots[material.slot]
                batch.fill(frame, material, job.points, settings: settings[job.material])
                if let hosted = job.hosted {
                    results.put(hosted.colors(batch), next)
                } else {
                    slot.own[lane].inputs = material.inputs
                    results.put(slot.own[lane].colors(batch), next)
                }
            }
        }
        let count = max(1, min(lanes, jobs.count, Int(min(work / RasterMaterials3D.laneWork, Double(lanes)).rounded(.up))))
        if count == 1 { run(0) } else { DispatchQueue.concurrentPerform(iterations: count, execute: run) }
        colors = results.colors
    }

    private func prepare(_ material: RasterMaterial3D, _ lanes: Int) -> SceneMaterialRunner3D? {
        let at = material.slot
        if let hosted = material.inputs.map({ runner(material, $0) }) ?? slots[at].hosted { return hosted }
        while slots[at].own.count < lanes, let made = RasterMachineRunner3D(slots[at].program) { slots[at].own.append(made) }
        return nil
    }

    private func runner(_ material: RasterMaterial3D, _ inputs: RasterMaterialInputs3D) -> SceneMaterialRunner3D? {
        let known = bound[material.node], stamp = inputs.stamp, isSame = known?.inputs === inputs && known?.slot == material.slot
        if isSame, known?.stamp == stamp { return known?.runner }
        var runner = isSame ? known?.runner : nil
        runner = runner ?? provider?(slots[material.slot].program)
        if runner?.bind(inputs.pictures) != true { runner = nil }
        bound[material.node] = (inputs, material.slot, stamp, runner)
        return runner
    }
}

final class RasterParts3D {
    private let lock = NSLock()
    private(set) var parts: [[(band: Int, seen: RasterBandPoints3D)]]

    init(_ count: Int) { parts = Array(repeating: [], count: count) }

    func put(_ part: [(band: Int, seen: RasterBandPoints3D)], _ index: Int) {
        lock.lock()
        defer { lock.unlock() }
        parts[index] = part
    }
}
