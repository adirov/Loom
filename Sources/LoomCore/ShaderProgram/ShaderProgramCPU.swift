import CLoomBridge
import Foundation
import LoomBridge

struct LoomShaderLanes {
    var r = [SIMD4<Float>](repeating: .zero, count: 8 + LoomShaderInput.allCases.count * 4 + 5)
    var started: UInt32 = 15
    var active: UInt32 = 15
    var skipped: UInt32 = 0
    var left: UInt32 = 0
}

public final class LoomShaderMachine {
    public typealias Sampler = (LoomShaderImage, SIMD2<Float>, Float?) -> SIMD4<Float>
    public static let maxRegisters = 262_144
    static let maxLevels = 256
    public let kind: LoomShaderKind
    public let cost: Double
    public let bytes: Int
    let worker: LoomBridgeObject
    private let used: UInt64
    private var changes: UInt64 = 0
    private(set) var lanes = LoomShaderLanes()
    private final class SampleSlot {
        private static let lock = NSLock()
        private static let slots = (0..<64).map { SampleSlot(UInt64($0)) }
        private static var free = slots
        private static var extra: [UInt64: SampleSlot] = [:]
        private static var next = UInt64(slots.count)
        let id: UInt64
        var body: Sampler?

        private init(_ id: UInt64) { self.id = id }

        static func take() -> SampleSlot {
            lock.withLock {
                if let slot = free.popLast() { return slot }
                let slot = SampleSlot(next)
                extra[next] = slot
                next += 1
                return slot
            }
        }

        static func lookup(_ id: UInt64) -> Sampler? {
            if id < slots.count { return slots[Int(id)].body }
            return lock.withLock { extra[id]?.body }
        }

        func release() {
            body = nil
            Self.lock.withLock {
                if id < Self.slots.count { Self.free.append(self) }
                else { Self.extra[id] = nil }
            }
        }
    }

    private var slot: SampleSlot?
    public var sampler: Sampler {
        get { slot?.body ?? { _, _, _ in .zero } }
        set {
            if slot == nil { slot = SampleSlot.take() }
            slot?.body = newValue
        }
    }

    deinit { slot?.release() }

    public init(_ program: LoomShaderProgram) throws {
        let info = try program.compiled()
        var words = [UInt64](repeating: 0, count: 3)
        do {
            worker = try withExtendedLifetime(info) { try LoomBridgeObject(loom_shader_machine(info.id)) }
            guard loom_shader_info(worker.id, &words, 3) == LOOM_BRIDGE_DONE else { throw LoomBridgeError.failed }
        } catch {
            throw LoomShaderProgramError("shader program does not fit the CPU evaluator")
        }
        kind = program.kind
        cost = Double(bitPattern: words[0])
        used = words[1]
        bytes = Int(words[2])
    }

    public func uses(_ input: LoomShaderInput) -> Bool { used & (1 << input.rawValue) != 0 }

    @inline(__always)
    private func update(_ input: LoomShaderInput) -> Int {
        changes |= 1 << (8 + input.rawValue)
        return 8 + 4 * input.rawValue
    }

    public func set(_ input: LoomShaderInput, _ v: SIMD4<Float>) {
        guard uses(input) else { return }
        let at = update(input)
        for k in 0..<min(4, input.type.components) { lanes.r[at + k] = SIMD4(repeating: v[k]) }
    }

    public func set(_ input: LoomShaderInput, _ values: [Float]) {
        guard uses(input) else { return }
        let at = update(input)
        for k in 0..<min(values.count, input.type.components) { lanes.r[at + k] = SIMD4(repeating: values[k]) }
    }

    public func set(_ input: LoomShaderInput, lanes x: SIMD4<Float>, _ y: SIMD4<Float> = .zero, _ z: SIMD4<Float> = .zero, _ w: SIMD4<Float> = .zero) {
        guard uses(input) else { return }
        let at = update(input)
        self.lanes.r[at] = x
        self.lanes.r[at + 1] = y
        self.lanes.r[at + 2] = z
        self.lanes.r[at + 3] = w
    }

    public func setArgument(_ index: Int, _ v: SIMD4<Float>) {
        guard (0..<8).contains(index) else { return }
        changes |= 1 << index
        lanes.r[index] = v
    }

    private static let samplePixel: LoomShaderSample = { context, image, x, y, hasLevel, level in
        guard let texture = LoomShaderImage(rawValue: Int(image)), let sample = SampleSlot.lookup(context) else { return LoomShaderColor() }
        let pixel = sample(texture, SIMD2(x, y), hasLevel ? level : nil)
        return LoomShaderColor(r: pixel.x, g: pixel.y, b: pixel.z, a: pixel.w)
    }

    func withSampler<Result>(_ body: (LoomShaderSample?, UInt64) -> Result) -> Result {
        guard let slot else { return body(nil, 0) }
        return withExtendedLifetime(self) { body(Self.samplePixel, slot.id) }
    }

    private func evaluate(_ mode: UInt32) -> SIMD16<Float> {
        var answers = SIMD16<Float>.zero
        let state = withSampler { sample, context in
            loom_shader_run(worker.id, changes, lanes.r, lanes.r.count * 4, mode, &answers, 16, sample, context)
        }
        guard state == LOOM_BRIDGE_DONE else { return .zero }
        changes = 0
        lanes.started = mode == 16 ? 1 : mode
        lanes.active = 0
        return answers
    }

    public func place() -> [Float] {
        guard kind == .place else { return [] }
        let v = evaluate(16)
        return (0..<16).map { v[$0] }
    }

    public func run() -> SIMD4<Float> {
        let v = evaluate(1)
        return SIMD4(v[0], v[4], v[8], v[12])
    }

    public func run(_ points: SIMDMask<SIMD4<Int32>>) -> (x: SIMD4<Float>, y: SIMD4<Float>, z: SIMD4<Float>, w: SIMD4<Float>) {
        let mask = SIMD4<UInt32>.zero.replacing(with: SIMD4(1, 2, 4, 8), where: points).wrappedSum()
        let v = evaluate(mask)
        return (v.lowHalf.lowHalf, v.lowHalf.highHalf, v.highHalf.lowHalf, v.highHalf.highHalf)
    }

    @discardableResult
    public func draw(width: Int, height: Int, budget: Double, into pixels: inout [SIMD4<Float>]) -> Bool {
        guard kind == .fill, (1...16_384).contains(width), (1...16_384).contains(height),
              pixels.count == width * height, pixels.count <= 16 << 20, cost.isFinite, budget.isFinite,
              cost * Double(pixels.count) <= budget else { return false }
        let state = withSampler { sample, context in
            loom_shader_draw(worker.id, changes, lanes.r, lanes.r.count * 4, width, &pixels, width * height * 4, budget, sample, context)
        }
        if state == LOOM_BRIDGE_DONE { changes = 0 }
        return state == LOOM_BRIDGE_DONE
    }

    package static func workload(_ packed: [Float], width: Int, height: Int, size: SIMD2<Float>) -> (count: Int, boxes: Double, covered: Double) {
        let work = loom_shader_workload(packed, packed.count, width, height, size.x, size.y)
        return (work.count, work.boxes, work.covered)
    }

    package static func bgra(_ color: [SIMD4<Float>], covers: Bool = true) -> [UInt8] {
        guard !color.isEmpty, color.count <= 16 << 20 else { return [] }
        let count = color.count * 4
        var result = [UInt8](repeating: 0, count: count)
        return loom_shader_bgra(color, count, covers, &result, count) == LOOM_BRIDGE_DONE ? result : []
    }

    package func drawRecords(_ packed: [Float], width: Int, size: SIMD2<Float>, arguments: [SIMD4<Float>], time: Float,
                             into pixels: inout [SIMD4<Float>]) -> Bool {
        Self.drawRecords(packed, fragment: self, width: width, size: size, arguments: arguments, time: time, into: &pixels)
    }

    package static func drawRecords(_ packed: [Float], fragment: LoomShaderMachine?, width: Int, size: SIMD2<Float>,
                                    arguments: [SIMD4<Float>], time: Float, texture: [UInt8] = [], columns: Int = 0, linear: Bool = false, allowNonFiniteArguments: Bool = false,
                                    into pixels: inout [SIMD4<Float>]) -> Bool {
        guard !packed.isEmpty, packed.count.isMultiple(of: 20), packed.count / 20 <= LoomShaderCode.maxAppInstances,
              (1...16_384).contains(width), !pixels.isEmpty, pixels.count <= 16 << 20, pixels.count.isMultiple(of: width) else { return false }
        var params = [time]
        for v in arguments.prefix(8) { params.append(contentsOf: [v.x, v.y, v.z, v.w]) }
        let floats = pixels.count * 4
        func draw(_ sample: LoomShaderSample?, _ context: UInt64) -> Bool {
            loom_shader_records(fragment?.worker.id ?? 0, size.x, size.y, width, params, params.count, packed, packed.count,
                                texture, texture.count, columns, linear, allowNonFiniteArguments, &pixels, floats, sample, context) == LOOM_BRIDGE_DONE
        }
        guard let fragment else { return draw(nil, 0) }
        return fragment.kind == .instance && fragment.cost.isFinite && fragment.withSampler(draw)
    }
}
