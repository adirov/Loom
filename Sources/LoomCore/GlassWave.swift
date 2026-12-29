import CLoomBridge
import Foundation
import LoomBridge

private struct GlassWaveStorage {
    private var object: LoomBridgeObject?

    init(_ answer: LoomBridgeAnswer) { object = try? LoomBridgeObject(answer) }

    func read<T>(_ action: (UInt64) -> T) -> T {
        withExtendedLifetime(object) { action(object?.id ?? 0) }
    }

    @discardableResult
    mutating func write<T>(_ action: (UInt64) -> T) -> T {
        if !isKnownUniquelyReferenced(&object) { object = try? LoomBridgeObject(read(loom_wave_copy)) }
        return read(action)
    }

    var state: LoomWaveState { read(loom_wave_state) }

    mutating func setLevel(_ level: CGFloat) { write { loom_wave_set_level($0, Double(level)) } }
    mutating func advance(_ seconds: CGFloat) { write { loom_wave_advance($0, Double(seconds)) } }

    func parameters(_ width: CGFloat, _ settings: LoomWaveSettings, flat: Bool, count: Int) -> [Float] {
        var values = [Float](repeating: 0, count: count)
        _ = read { loom_wave_parameters($0, Double(width), settings, flat, &values, count) }
        return values
    }
}

public struct LoomGlassWaveRandom {
    private var state: UInt64

    public init(seed: Int? = nil) { state = loom_wave_random(Int64(seed ?? 0), seed != nil) }

    public mutating func next() -> Double {
        let draw = loom_wave_next(state)
        state = draw.state
        return draw.value
    }
}

public struct LoomGlassWaveSpec: Equatable {
    public static let shadowBlur = 6.0
    public static let shadowDrop = 2.0
    public static let rimWidth = 1.0

    public var rest: CGFloat
    public var maxLevel: CGFloat
    public var crests: Int
    public var amplitude: CGFloat
    public var travel: CGFloat
    public var colors: [Value]
    public var flat: Bool
    public var animated: Bool
    public var seed: Int?
    public var disc: CGFloat?

    public init(_ value: Value = .null) {
        let fields: LoomRecord?
        if case let .record(r) = value { fields = r } else { fields = nil }
        func number(_ key: String) -> Double { fields?[key]?.asDouble ?? .nan }
        let spec = loom_wave_settings(.init(rest: number("rest"), maximum: number("max"), crests: number("crests"),
                                            amplitude: number("amplitude"), travel: number("travel"), disc: number("disc")))
        rest = CGFloat(spec.rest)
        maxLevel = CGFloat(spec.maximum)
        crests = Int(spec.crests)
        amplitude = CGFloat(spec.amplitude)
        travel = CGFloat(spec.travel)
        disc = spec.disc > 0 ? CGFloat(spec.disc) : nil
        colors = fields?["colors"]?.asList ?? []
        flat = fields?["flat"]?.isTruthy ?? false
        animated = fields?["animated"].map { $0 == .null || $0.isTruthy } ?? true
        seed = fields?["seed"]?.asInt
    }

    fileprivate var settings: LoomWaveSettings {
        .init(rest: Double(rest), maximum: Double(maxLevel), crests: Double(crests),
              amplitude: Double(amplitude), travel: Double(travel), disc: Double(disc ?? 0))
    }

    public var overflow: CGFloat { CGFloat(loom_wave_overflow(settings)) }
    public var height: CGFloat { disc.map(LoomGlassDiscModel.side) ?? rest + overflow }
    public func edgeInset(width: CGFloat) -> CGFloat { CGFloat(loom_wave_edge_inset(settings, Double(width))) }
}

public struct LoomGlassWaveModel {
    public static let pointCount = 6
    private var storage: GlassWaveStorage

    public init(crests: Int = 3, seed: Int? = nil) {
        storage = GlassWaveStorage(loom_wave_bar(crests, Int64(seed ?? 0), seed != nil))
    }

    public var target: CGFloat { CGFloat(storage.state.target) }
    public var level: CGFloat { CGFloat(storage.state.level) }
    public mutating func setLevel(_ value: CGFloat) { storage.setLevel(value) }
    public mutating func advance(by seconds: CGFloat) { storage.advance(seconds) }
    public static func ease(_ x: CGFloat) -> CGFloat { CGFloat(loom_wave_ease(Double(x))) }

    public func parameters(width: CGFloat, spec: LoomGlassWaveSpec) -> [Float] {
        storage.parameters(width, spec.settings, flat: spec.flat, count: 3 * (Self.pointCount * 4 + 2) + 4)
    }
}

public struct LoomGlassDiscModel {
    public static let pointCount = 8, sampleCount = 256
    private var storage: GlassWaveStorage

    public init(seed: Int? = nil) { storage = GlassWaveStorage(loom_wave_disc(Int64(seed ?? 0), seed != nil)) }
    public static func side(disc: CGFloat) -> CGFloat { CGFloat(loom_wave_disc_side(Double(disc))) }
    public var presence: CGFloat { CGFloat(storage.state.presence) }
    public var target: CGFloat { CGFloat(storage.state.target) }
    public var level: CGFloat { CGFloat(storage.state.level) }
    public var active: Bool { storage.state.active }
    public var settled: Bool { storage.state.settled }
    public mutating func setLevel(_ value: CGFloat) { storage.setLevel(value) }
    public mutating func setActive(_ value: Bool) { storage.write { loom_wave_set_active($0, value) } }
    public mutating func advance(by seconds: CGFloat) { storage.advance(seconds) }

    public func parameters(disc: CGFloat, flat: Bool) -> [Float] {
        storage.parameters(disc, .init(), flat: flat, count: 3 * (Self.pointCount * 4 + 2) + 2)
    }
}
