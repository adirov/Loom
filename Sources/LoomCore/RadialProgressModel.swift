import CLoomBridge
import LoomGeometry

public enum RadialProgressFlowCache {
    private static var paths: [[CGFloat]: RadialProgressFlowPath] = [:]

    public static func path(diameter: CGFloat, center: LoomPoint, radius: CGFloat) -> RadialProgressFlowPath {
        let key = [diameter, center.y, radius]
        if let hit = paths[key] { return hit }
        let made = RadialProgressFlowPath.make(diameter: diameter, ringCenter: center, ringRadius: radius)
        if paths.count >= 8 { paths.removeAll() }
        paths[key] = made
        return made
    }
}

public enum RadialGlyph: Hashable {
    case none, remote, fetching, impossible, play, success, icon(String)

    public init(_ s: String, icon: String) {
        switch s {
        case "remote", "download": self = .remote
        case "fetching", "loading", "cancel": self = .fetching
        case "impossible", "impossibleFetching": self = .impossible
        case "play": self = .play
        case "success", "done", "check": self = .success
        case "icon": self = icon.isEmpty ? .none : .icon(icon)
        default: self = .none
        }
    }
}

public struct RadialState: Equatable {
    public var glyph: RadialGlyph
    public var progress: CGFloat
    public var force: Bool

    public init(glyph: RadialGlyph, progress: CGFloat, force: Bool) {
        self.glyph = glyph
        self.progress = progress
        self.force = force
    }
}

extension LoomRadialTrack {
    public var end: Double { start + delay + duration }
    fileprivate var shown: LoomRadialTrack? { curve == 0 ? nil : self }
}

public struct RadialProgressRing {
    public let alpha: CGFloat
    public let displayedProgress: CGFloat
    public let targetProgress: CGFloat
    public let progressTrack: LoomRadialTrack?
    public let alphaTrack: LoomRadialTrack?
}

public struct RadialProgressModel {
    public static let rotationSpeed = CGFloat.pi
    private static let start = RadialProgressModel(LoomRadialModel())

    private var numbers: LoomRadialModel
    private var icons = ["", "", ""]

    public init() { self = Self.start }

    private init(_ empty: LoomRadialModel) {
        numbers = empty
        _ = change(LOOM_RADIAL_START)
    }

    public var diameter: CGFloat { get { numbers.diameter } set { numbers.diameter = newValue } }
    public var lineWidth: CGFloat { get { numbers.line_width } set { numbers.line_width = newValue } }
    public var twist: Bool { get { numbers.twist != 0 } set { numbers.twist = newValue ? 1 : 0 } }
    public var clockwise: Bool { get { numbers.clockwise != 0 } set { numbers.clockwise = newValue ? 1 : 0 } }
    public var hasCancelIcon: Bool { get { numbers.has_cancel_icon != 0 } set { numbers.has_cancel_icon = newValue ? 1 : 0 } }
    public var finishRingFadeOnUpdate: Bool { get { numbers.finishes_ring_fade != 0 } set { numbers.finishes_ring_fade = newValue ? 1 : 0 } }
    public var scale: CGFloat { get { numbers.scale } set { numbers.scale = newValue } }

    public var state: RadialState { RadialState(glyph: glyph(numbers.glyph), progress: numbers.progress, force: numbers.force != 0) }
    public var ring: RadialProgressRing {
        RadialProgressRing(alpha: numbers.ring_alpha, displayedProgress: numbers.ring_progress, targetProgress: numbers.ring_target, progressTrack: numbers.progress_track.shown, alphaTrack: numbers.alpha_track.shown)
    }
    public var morphTrack: LoomRadialTrack? { numbers.morph_track.shown }
    public var swapTrack: LoomRadialTrack? { numbers.swap_track.shown }
    public var flowTrack: LoomRadialTrack? { numbers.flow_track.shown }
    public var isAnimating: Bool { ring.progressTrack != nil || ring.alphaTrack != nil || morphTrack != nil || swapTrack != nil || flowTrack != nil }
    public var rotating: Bool { numbers.rotates != 0 }
    public var horizon: Double { numbers.horizon }

    public var ringCenter: LoomPoint { RadialProgressGlyphGeometry.ringCenter(diameter: diameter, scale: scale) }
    public var ringRadius: CGFloat { RadialProgressGlyphGeometry.ringPathDiameter(diameter: diameter, lineWidth: lineWidth, twist: twist) / 2 }
    public func flowPath() -> RadialProgressFlowPath { RadialProgressFlowCache.path(diameter: diameter, center: ringCenter, radius: ringRadius) }

    private static let firstIcon = 6.0

    fileprivate func glyph(_ number: Double) -> RadialGlyph {
        switch number {
        case 1: return .remote
        case 2: return .fetching
        case 3: return .impossible
        case 4: return .play
        case 5: return .success
        case Self.firstIcon...: return .icon(icons[Int(number - Self.firstIcon)])
        default: return .none
        }
    }

    private mutating func number(_ glyph: RadialGlyph) -> Double {
        switch glyph {
        case .none: return 0
        case .remote: return 1
        case .fetching: return 2
        case .impossible: return 3
        case .play: return 4
        case .success: return 5
        case let .icon(name):
            let place = icons.firstIndex(of: name) ?? icons.indices.first { ![numbers.glyph, numbers.swap_from].contains(Self.firstIcon + Double($0)) } ?? 0
            icons[place] = name
            return Self.firstIcon + Double(place)
        }
    }

    private mutating func change(_ kind: UInt32, at time: Double = 0, glyph: Double = 0, progress: CGFloat = 0, flags: UInt32 = 0) -> Bool {
        loom_radial_change(kind, time, glyph, progress, flags, &numbers, Self.length) == LOOM_BRIDGE_DONE
    }

    public mutating func set(_ new: RadialState, animated: Bool, at time: Double, reduceMotion: Bool) {
        let flags = (new.force ? LOOM_RADIAL_FORCE : 0) | (animated ? LOOM_RADIAL_ANIMATED : 0) | (reduceMotion ? LOOM_RADIAL_REDUCED : 0)
        if !change(LOOM_RADIAL_SET, at: time, glyph: number(new.glyph), progress: new.progress, flags: flags) { self = RadialProgressModel() }
    }

    public mutating func advance(to time: Double) {
        if !change(LOOM_RADIAL_ADVANCE, at: time) { self = RadialProgressModel() }
    }

    private static let length = MemoryLayout<LoomRadialModel>.size / MemoryLayout<Double>.size
    private static let frameLength = MemoryLayout<LoomRadialFrame>.size / MemoryLayout<Double>.size

    fileprivate func read(_ kind: UInt32, at time: Double) -> RadialFrame {
        var numbers = numbers, frame = LoomRadialFrame()
        if loom_radial_frames(kind, time, &numbers, Self.length, &frame, Self.frameLength) != LOOM_BRIDGE_DONE { frame = LoomRadialFrame() }
        return RadialFrame(frame, glyph: glyph)
    }

    public func frame(at time: Double) -> RadialFrame { read(LOOM_RADIAL_LATER, at: time) }
    public func frames(from time: Double) -> [RadialFrame] {
        var numbers = numbers, frames = [LoomRadialFrame](repeating: LoomRadialFrame(), count: 7)
        guard loom_radial_frames(LOOM_RADIAL_TO_THE_END, time, &numbers, Self.length, &frames, frames.count * Self.frameLength) == LOOM_BRIDGE_DONE else { return [] }
        return frames.prefix { $0.is_shown != 0 }.map { RadialFrame($0, glyph: glyph) }
    }
}

public struct RadialSpin: Equatable {
    public static let turn = Double(2 * CGFloat.pi / RadialProgressModel.rotationSpeed)

    public let begin: Double
    public let from: CGFloat
    public let duration: Double

    public init?(_ frames: [RadialFrame]) {
        guard let last = frames.lastIndex(where: \.rotating) else { return nil }
        begin = frames[last].rotationBegin
        from = frames[last].rotationFrom
        duration = last + 1 < frames.count ? max(0, frames[last + 1].time - begin) : .infinity
    }

    public func angle(at time: Double) -> Double {
        let elapsed = time - begin
        guard elapsed >= 0, elapsed < duration else { return 0 }
        return Double(from) + elapsed.truncatingRemainder(dividingBy: Self.turn) / Self.turn * 2 * .pi
    }
}

public struct RadialSpinState {
    public enum Change: Equatable { case keep, stop, turn(RadialSpin) }

    public private(set) var shown: RadialSpin?

    public init() {}

    public mutating func change(to next: RadialSpin?, isTurning: Bool) -> Change {
        guard next != shown || next != nil && !isTurning else { return .keep }
        shown = next
        return next.map { .turn($0) } ?? .stop
    }
}

public enum RadialRingPicture: Equatable {
    case arc(RadialRingKey, opacity: CGFloat)
    case cut(RadialRingKey)
    case uncut
    case unchanged

    public init(_ ring: RadialRingKey, cutout: Bool, masked: Bool, resting: Bool) {
        if !cutout {
            let fades = ring.alpha > 0 && ring.alpha < 1
            self = fades ? .arc(RadialRingKey(alpha: 1, progress: ring.progress), opacity: ring.alpha) : .arc(ring, opacity: 1)
        } else if ring.alpha > 0 || masked && !resting {
            self = .cut(ring)
        } else {
            self = resting ? .uncut : .unchanged
        }
    }
}

@dynamicMemberLookup
public struct RadialFrame {
    public enum Content: Hashable {
        case glyph(RadialGlyph)
        case morph(CGFloat, stem: Bool)
    }

    public let time: Double
    public let rotating: Bool
    public let rotationBegin: Double
    public let rotationFrom: CGFloat
    public let ring: RadialRingKey
    public let body: RadialBodyKey
    private let drawn: RadialBodyKey

    public init(_ m: RadialProgressModel, at time: Double) { self = m.read(LOOM_RADIAL_AS_IT_IS, at: time) }

    fileprivate init(_ frame: LoomRadialFrame, glyph: (Double) -> RadialGlyph) {
        (time, rotating, rotationBegin, rotationFrom) = (frame.time, frame.rotates != 0, frame.rotation_begin, frame.rotation_from)
        ring = RadialRingKey(alpha: frame.ring_alpha, progress: frame.ring_progress)
        (body, drawn) = (RadialBodyKey(frame.body, glyph: glyph), RadialBodyKey(frame.drawn, glyph: glyph))
    }

    public subscript<Part>(dynamicMember part: KeyPath<RadialBodyKey, Part>) -> Part { drawn[keyPath: part] }
}

public struct RadialBodyKey: Hashable {
    public var content: RadialFrame.Content
    public var alpha: CGFloat
    public var scale: CGFloat
    public var old: RadialFrame.Content?
    public var oldAlpha: CGFloat
    public var oldScale: CGFloat
    public var flow: CGFloat?
}

private extension RadialBodyKey {
    init(_ body: LoomRadialBody, glyph: (Double) -> RadialGlyph) {
        func content(_ kind: Double, _ value: Double) -> RadialFrame.Content { kind < 0 ? .morph(value, stem: kind == -2) : .glyph(glyph(kind)) }
        self.init(content: content(body.content, body.value), alpha: body.alpha, scale: body.scale, old: body.old == -3 ? nil : content(body.old, body.old_value),
                  oldAlpha: body.old_alpha, oldScale: body.old_scale, flow: body.has_flow == 0 ? nil : body.flow)
    }
}

public struct RadialRingKey: Hashable {
    public var alpha: CGFloat
    public var progress: CGFloat
}
