#if DEBUG || LOOM_BENCH || LOOM_PORTABLE
import LoomGeometry

struct GPUIAnimationSource {
    struct Clock {
        var begin = 0.0
        var speed = 1.0
        var offset = 0.0
        var duration = 0.0
        var repeatCount = 0.0
        var repeatDuration = 0.0
        var reverses = false
        var fillsBefore = false
        var fillsAfter = false
        var ends = true
    }

    struct Property {
        var path: String?
        var isAdditive = false
        var isCumulative = false
        var hasValueFunction = false
    }

    struct Basic {
        var from: Any?
        var to: Any?
        var hasBy = false
        var spring: (mass: Double, stiffness: Double, damping: Double, velocity: Double)?
    }

    struct Keys {
        enum Mode { case linear, discrete, smooth }

        var values: [Any]?
        var times: [Double]?
        var eases: [GPUILayerTracks.Ease] = []
        var mode = Mode.linear
        var followsPath = false
        var rotates = false
    }

    enum Kind {
        case group([GPUIAnimationSource?])
        case basic(Property, Basic)
        case keys(Property, Keys)
        case transition
        case other
    }

    var clock: Clock
    var ease: GPUILayerTracks.Ease?
    var kind: Kind
}

extension GPUILayerTracks.Timing {
    init?(_ clock: GPUIAnimationSource.Clock, inherited: Double = 0.25) {
        self.init(begin: clock.begin, speed: clock.speed, offset: clock.offset, duration: clock.duration, inherited: inherited,
                  repeatCount: clock.repeatCount, repeatDuration: clock.repeatDuration, reverses: clock.reverses,
                  fillsBefore: clock.fillsBefore, fillsAfter: clock.fillsAfter, ends: clock.ends)
    }
}

private extension GPUIAnimationSource {
    var showsTheModel: Bool {
        switch kind {
        case .transition: return true
        case let .basic(property, basic): return !property.isAdditive && !basic.hasBy && basic.from == nil && basic.to == nil
        case .group, .keys, .other: return false
        }
    }

    var property: Property? {
        switch kind {
        case let .basic(property, _), let .keys(property, _): return property
        case .group, .transition, .other: return nil
        }
    }

    var values: [Any?]? {
        switch kind {
        case let .basic(_, basic): return basic.hasBy || basic.from == nil && basic.to == nil ? nil : [basic.from, basic.to]
        case let .keys(_, keys):
            guard !keys.followsPath, keys.mode != .smooth, !keys.rotates, let values = keys.values, values.count > 1 else { return nil }
            return values
        case .group, .transition, .other: return nil
        }
    }

    func curve(_ points: [SIMD4<Double>?]) -> GPUILayerTracks.Curve? {
        switch kind {
        case let .basic(_, basic):
            guard let spring = basic.spring else { return .ease(ease ?? .init(), from: points[0], to: points[1]) }
            guard ease?.isLinear ?? true else { return nil }
            return GPUILayerTracks.Spring(mass: spring.mass, stiffness: spring.stiffness, damping: spring.damping, velocity: spring.velocity).map {
                .spring($0, from: points[0], to: points[1])
            }
        case let .keys(_, keys):
            let values = points.compactMap { $0 }, isDiscrete = keys.mode == .discrete
            guard values.count == points.count else { return nil }
            return GPUILayerTracks.keyTimes(keys.times, count: values.count, discrete: isDiscrete).map {
                .keys(ease ?? .init(), times: $0, values: values, eases: keys.eases, isDiscrete: isDiscrete)
            }
        case .group, .transition, .other: return nil
        }
    }
}

protocol GPUILookValues {
    func matrix(_ value: Any?) -> LoomTransform3D?
    func background(_ value: Any?) -> SIMD4<Double>?
    func shadowOpacity(_ value: Any?) -> Double?
    func shadow(_ value: Any?) -> GPUIOutline?
    func picture(_ value: Any?) -> AnyObject?
    func outline(_ value: Any?) -> GPUIOutline?
}

extension GPUILayerTracks {
    typealias Reading = (Target, Any) -> SIMD4<Double>?

    init?(_ sources: [GPUIAnimationSource?], transform: LoomTransform3D?, looks: (any GPUILookValues)? = nil, value: @escaping Reading) {
        var reader = GPUITrackReader(turnsModel: transform.map { GPUIAnimated.parts($0) == nil } ?? false, looks: looks, value: value)
        for source in sources {
            guard let source, source.clock.begin != 0, reader.read(source) else { return nil }
        }
        self.init(reader.tracks, pictures: reader.pictures, outlines: reader.outlines, transform: transform)
    }
}

private struct GPUITrackReader {
    typealias Tracks = GPUILayerTracks
    typealias Value = SIMD4<Double>

    let turnsModel: Bool
    let looks: (any GPUILookValues)?
    let value: Tracks.Reading
    var tracks: [Tracks.Track] = []
    var pictures: [AnyObject?] = []
    var outlines: [GPUIOutline] = []

    mutating func read(_ source: GPUIAnimationSource) -> Bool {
        guard case let .group(children) = source.kind else { return read(source, inherited: 0.25) }
        guard let timing = Tracks.Timing(source.clock) else { return false }
        let first = tracks.count
        for child in children {
            guard let child, read(child, inherited: timing.duration) else { return false }
        }
        for index in tracks.indices.dropFirst(first) {
            tracks[index].group = timing
            tracks[index].groupEase = source.ease ?? Tracks.Ease()
        }
        return true
    }

    private mutating func read(_ source: GPUIAnimationSource, inherited: Double) -> Bool {
        guard let timing = Tracks.Timing(source.clock, inherited: inherited) else { return false }
        guard !source.showsTheModel else { return add(.unseen, timing, .ease(.init(), from: nil, to: nil)) }
        guard let property = source.property, let path = property.path, let target = Tracks.Target(path), !property.hasValueFunction,
              !property.isCumulative, !property.isAdditive || !target.scales && !target.isLook, let values = source.values else { return false }
        guard !target.isLook, target != .transform || !turnsModel else { return readLook(source, target, timing, values) }
        let points = values.map { $0.flatMap { value(target, $0) } }
        guard zip(values, points).allSatisfy({ $0 == nil || $1 != nil }) else { return target == .transform && readLook(source, target, timing, values) }
        guard !property.isAdditive || points.allSatisfy({ $0 != nil }) else { return false }
        return add(target, timing, source.curve(points), isAdditive: property.isAdditive)
    }

    private mutating func add(_ target: Tracks.Target, _ timing: Tracks.Timing, _ curve: Tracks.Curve?, isAdditive: Bool = false) -> Bool {
        guard let curve else { return false }
        tracks.append(.init(target: target, timing: timing, curve: curve, isAdditive: isAdditive))
        return true
    }

    private mutating func readLook(_ source: GPUIAnimationSource, _ target: Tracks.Target, _ timing: Tracks.Timing, _ values: [Any?]) -> Bool {
        guard let looks, !tracks.contains(where: { $0.target == target }) else { return false }
        func curve(_ points: [Value]) -> Tracks.Curve? { points.count == values.count ? source.curve(points) : nil }
        switch target {
        case .transform:
            let turned = values.compactMap { looks.matrix($0).flatMap(GPUIAnimated.turnedParts) }
            guard let angles = GPUIAnimated.shortestTurns(turned.map(\.angle)) else { return false }
            return add(target, timing, curve(turned.map(\.parts))) && add(.angle, timing, curve(angles.map { Value(repeating: $0) }))
        case .background:
            return add(target, timing, curve(values.compactMap(looks.background)))
        case .shadowOpacity:
            return add(target, timing, curve(values.compactMap { looks.shadowOpacity($0).map { Value(repeating: $0) } }))
        case .shadowBox:
            guard let boxes = GPUIRoundedBox.morph(values.compactMap(looks.shadow)) else { return false }
            return add(target, timing, curve(boxes.map(\.sides))) && add(.shadowCorner, timing, curve(boxes.map(\.radii)))
        case .picture:
            let first = pictures.count
            pictures += values.map(looks.picture)
            return add(target, timing, curve((first ..< pictures.count).map { Value(repeating: Double($0)) }))
        case .outline:
            let shapes = values.compactMap(looks.outline)
            guard shapes.count == values.count, shapes.allSatisfy(shapes[0].matches) else { return false }
            outlines = shapes
            return add(target, timing, curve(shapes.indices.map { Value(repeating: Double($0)) }))
        default:
            return false
        }
    }
}
#endif
