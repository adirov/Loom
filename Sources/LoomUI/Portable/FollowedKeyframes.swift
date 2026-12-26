import Foundation
import LoomCore
import LoomCoreAnimation
import LoomGeometry

struct LoomPlayedKeyframes {
    let clock: LoomKeyframeClock
    let frames: LoomKeyframes

    init(_ frames: LoomKeyframes, within limits: LoomLimits, from now: Double) {
        self.frames = limits.motion.limited(frames)
        clock = LoomKeyframeClock(self.frames, from: now)
    }

    func isFollowed(own: Bool, at now: Double) -> Bool {
        clock.progress(at: now) != nil && LoomFollowRule.follows(repeats: frames.repeatCount, stays: frames.repeatCount == .infinity, own: own)
    }
}

struct LoomKeyframeStarts {
    private struct Start {
        let element: Element
        let frames: LoomKeyframes
        var played: LoomPlayedKeyframes?
    }

    private var starts: [ObjectIdentifier: Start] = [:]

    func isPlaying(at now: Double) -> Bool { starts.values.contains { $0.played?.clock.progress(at: now) != nil } }

    func played(by element: Element) -> LoomPlayedKeyframes? { starts[ObjectIdentifier(element)]?.played }

    mutating func keep(_ elements: [Element], samples: Bool) {
        starts = elements.reduce(into: [:]) { kept, element in
            guard let frames = element.style.keyframes, element.style.scrub == nil, !samples || !frames.sampled || !frames.canBeSampled(scrubbed: false) else { return }
            let known = starts[ObjectIdentifier(element)]
            kept[ObjectIdentifier(element)] = known?.frames == frames ? known : Start(element: element, frames: frames)
        }
    }

    mutating func begin(at now: Double, within limits: LoomLimits) {
        for (id, start) in starts where start.played == nil { starts[id]?.played = LoomPlayedKeyframes(start.frames, within: limits, from: now) }
    }
}

struct LoomFollowedPlace: Equatable {
    let transform: LoomTransform
    let viewport: CGRect?
}

struct LoomFollowedKeyframes {
    static let key = "loom.follow"
    static let fadeKey = "loom.followOpacity"

    private struct Move {
        let clock: LoomKeyframeClock
        private let geometry: LoomFollowGeometry
        private let tracks: [String: LoomKeyframeTrack]
        private let offset: CGPoint
        private let scale: CGSize
        private let side: CGFloat

        init?(_ played: LoomPlayedKeyframes, of element: Element, in geometry: LoomFollowGeometry) {
            tracks = ["x", "y", "scale", "scaleX", "scaleY"].reduce(into: [:]) { $0[$1] = played.frames.track($1) }
            guard !tracks.isEmpty else { return nil }
            let style = element.style
            (clock, self.geometry, side) = (played.clock, geometry, element.mirroredInParent ? -1 : 1)
            offset = CGPoint(x: style.offsetX, y: style.offsetY)
            scale = CGSize(width: style.scale * style.scaleX, height: style.scale * style.scaleY)
        }

        func transform(at now: Double) -> LoomTransform3D {
            guard let progress = clock.progress(at: now) else { return .identity }
            func value(_ name: String) -> Double? { tracks[name].map { $0.value(at: progress) } }
            func scaled(_ name: String, from rest: CGFloat, x: Bool) -> LoomTransform3D {
                (value(name) ?? value("scale")).map { geometry.scaled(to: $0, from: Double(rest), x: x, y: !x) } ?? .identity
            }
            var moved = scaled("scaleX", from: scale.width, x: true).concatenating(scaled("scaleY", from: scale.height, x: false))
            moved.m41 += value("x").map { CGFloat(geometry.offset(side * CGFloat($0), from: offset.x, along: .x)) } ?? 0
            moved.m42 += value("y").map { CGFloat(geometry.offset(CGFloat($0), from: offset.y, along: .y)) } ?? 0
            return moved
        }
    }

    let end: Double
    private let steps: [(move: Move?, clip: CGRect?)]
    private let fade: (clock: LoomKeyframeClock, track: LoomKeyframeTrack, level: Double)?

    init?<Poses: LoomHitPoseHost>(of element: Element, in starts: LoomKeyframeStarts, at now: Double, moves: Bool, fades: Bool, poses: Poses.Type, clips: (Element) -> Bool) {
        guard moves || fades else { return nil }
        let path = sequence(first: element, next: \.parent).map { source in
            (source, starts.played(by: source).flatMap { $0.isFollowed(own: source === element, at: now) ? $0 : nil })
        }
        var levels = LoomFollowedLevels(), fading: (clock: LoomKeyframeClock, track: LoomKeyframeTrack)?
        for (source, played) in path where fades {
            let track = played?.frames.track("opacity")
            if levels.add(Float(min(1, max(0, source.style.opacity))), moves: track != nil), let played, let track { fading = (played.clock, track) }
        }
        fade = fading.map { ($0.clock, $0.track, Double(levels.still)) }
        var steps: [(move: Move?, clip: CGRect?)] = [], space = CGAffineTransform.identity
        for (source, played) in path.reversed() where moves && !source.kind.isTransparent {
            let place = (Poses.pose(source) ?? .identity).concatenating(space)
            let geometry = LoomFollowGeometry(scaleX: space.a, scaleY: space.d, pivot: Poses.poseCenter(source).applying(place))
            let move = played.flatMap { Move($0, of: source, in: geometry) }, clip = source !== element && clips(source) ? source.frame.applying(place) : nil
            if move != nil || clip != nil { steps.append((move, clip)) }
            let scroll = source.kind.isScroll ? source.scrollOffset : .zero
            space = CGAffineTransform(translationX: source.frame.minX - scroll.x, y: source.frame.minY - scroll.y).concatenating(place)
        }
        let ends = steps.compactMap { $0.move?.clock.end }
        self.steps = ends.isEmpty ? [] : steps
        guard let end = (ends + [fade?.clock.end].compactMap { $0 }).max() else { return nil }
        self.end = end
    }

    func opacity(at now: Double) -> Double? {
        fade.flatMap { fade in fade.clock.progress(at: now).map { min(1, max(0, fade.track.value(at: $0))) * fade.level } }
    }

    func place(at now: Double) -> LoomFollowedPlace? {
        guard !steps.isEmpty else { return nil }
        var total = LoomTransform.identity, viewport: CGRect?
        for step in steps {
            if let next = step.move?.transform(at: now) {
                total = LoomTransform(a: next.m11, b: next.m12, c: next.m21, d: next.m22, tx: next.m41, ty: next.m42).concatenating(total)
            }
            guard [total.a, total.d, total.tx, total.ty].allSatisfy({ abs($0) <= 1e6 }) else { return nil }
            guard let clip = step.clip.map({ LoomRect($0).applying(total).cgRect }) else { continue }
            viewport = viewport.map { $0.intersection(clip) } ?? clip
        }
        return LoomFollowedPlace(transform: total, viewport: viewport)
    }
}
