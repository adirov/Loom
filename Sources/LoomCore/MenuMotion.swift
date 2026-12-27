import CLoomBridge
import Foundation

public struct LoomMenuMotion: Equatable {
    public var show: Double?, hide: Double?

    package let reveal: LoomMenuReveal

    public init(show: Double?, hide: Double?, reveal: Value? = nil) {
        func duration(_ seconds: Double) -> Double { loomRustControls ? loom_menu_time(seconds) : max(0, seconds) }
        (self.show, self.hide) = (show.map(duration), hide.map(duration))
        self.reveal = LoomMenuReveal(reveal)
    }
}

public struct LoomMenuBubble {
    public struct Frame: Equatable {
        package let fraction: Double
        public let scale: CGFloat, opacity: CGFloat, radius: CGFloat
    }

    public static let appearScale: CGFloat = 0.42, fadeDuration = 0.2
    package static let fadeStart = 0.1
    private static let fade = LoomTimingCurve(.named("default"))

    package let frames: [Frame], morphsCorner: Bool

    package init(fromScale: CGFloat, restingRadius: CGFloat, size: CGSize) {
        let pillRadius = Self.pillRadius(restingRadius, size), openness = Self.openness
        morphsCorner = pillRadius > restingRadius
        frames = openness.enumerated().map { index, open in
            Self.frame(open, fraction: Double(index) / Double(openness.count - 1), fromScale: fromScale, pillRadius: pillRadius, restingRadius: restingRadius)
        }
    }

    private static func pillRadius(_ restingRadius: CGFloat, _ size: CGSize) -> CGFloat {
        loomRustControls ? loom_bubble_pill(restingRadius, size.width, size.height) : max(restingRadius, floor(min(size.width, size.height) / 2))
    }

    private static func frame(_ open: CGFloat, fraction: Double, fromScale: CGFloat, pillRadius: CGFloat, restingRadius: CGFloat) -> Frame {
        if loomRustControls {
            let key = loom_bubble_key(open, fraction, fromScale, pillRadius, restingRadius)
            return Frame(fraction: key.fraction, scale: key.scale, opacity: key.opacity, radius: key.radius)
        }
        return Frame(fraction: fraction, scale: fromScale + (1 - fromScale) * open,
              opacity: opacity(open), radius: pillRadius + (restingRadius - pillRadius) * open)
    }

    public static func frame(at time: Double, fromScale: CGFloat = appearScale, restingRadius: CGFloat, size: CGSize) -> Frame? {
        if loomRustControls {
            let key = loom_bubble_frame(time, fromScale, restingRadius, size.width, size.height)
            return key.fraction < 0 ? nil : Frame(fraction: key.fraction, scale: key.scale, opacity: key.opacity, radius: key.radius)
        }
        guard time < duration else { return nil }
        let fraction = max(0, time / duration), place = fraction * Double(openness.count - 1), index = min(Int(place), openness.count - 2)
        let open = openness[index] + (openness[index + 1] - openness[index]) * CGFloat(place - Double(index))
        return frame(open, fraction: fraction, fromScale: fromScale, pillRadius: pillRadius(restingRadius, size), restingRadius: restingRadius)
    }

    public static func fadeOpacity(at time: Double) -> Double? {
        if loomRustControls { let alpha = loom_bubble_fade(time); return alpha < 0 ? nil : alpha }
        return time < fadeDuration ? 1 - fade.value(at: time / fadeDuration) : nil
    }

    public static func pose(opened: Double?, closed: Double?, at time: Double, still: Bool, restingRadius: CGFloat, size: CGSize) -> (scale: Double, opacity: Double, radius: Double, isMoving: Bool)? {
        if loomRustControls {
            let pose = loom_menu_pose(opened ?? .nan, closed ?? .nan, time, still, restingRadius, size.width, size.height)
            return pose.fraction < 0 ? nil : (pose.scale, pose.opacity, pose.radius, pose.fraction > 0)
        }
        guard let opened, closed == nil || !still else { return nil }
        let bubble = still ? nil : frame(at: time - opened, restingRadius: restingRadius, size: size)
        guard let fade = closed.map({ fadeOpacity(at: time - $0) }) ?? 1 else { return nil }
        return (Double(bubble?.scale ?? 1), Double(bubble?.opacity ?? 1) * fade, Double(bubble?.radius ?? restingRadius), bubble != nil || closed != nil)
    }

    private static let spring = LoomSpringCurve(omega: 24.5, damping: 0.84)
    package static let duration = loomRustControls ? loom_bubble_duration() : max(0.2, spring.settlingTime(distance: 1, tolerance: 0.002, limit: 0.7))

    package static let openness: [CGFloat] = {
        let count = loomRustControls ? loom_menu_frames(duration, 0) : max(2, Int(ceil(duration * 120)) + 1)
        if loomRustControls { return (0 ..< count).map { CGFloat(loom_bubble_open($0, count)) } }
        return (0 ..< count).map { index in
            index == count - 1 ? 1 : CGFloat(1 - spring.remaining(at: Double(index) / Double(count - 1) * duration))
        }
    }()

    package static func opacity(_ openness: CGFloat) -> CGFloat {
        if loomRustControls { return loom_bubble_opacity(openness) }
        let t = max(0, min(1, openness / 0.35))
        return t * t * (3 - 2 * t)
    }
}

package struct LoomMenuReveal: Equatable {
    private let samples: [[Double]]
    package let band: Double

    package init(_ reveal: Value?) {
        if case let .record(plan)? = reveal, case let .list(frames)? = plan["frames"], let height = plan["band"]?.asFiniteDouble {
            let values = frames.compactMap { frame -> [Double]? in
                guard case let .list(row) = frame, row.count == 4 else { return nil }
                let numbers = row.compactMap(\.asFiniteDouble); return numbers.count == 4 ? numbers : nil
            }
            if values.count == frames.count {
                let ok: Bool
                if loomRustControls { let flat = values.flatMap { $0 }; ok = loom_menu_reveal_valid(flat, flat.count, height) }
                else { ok = (2...120).contains(frames.count) && (0...1).contains(height) && values.allSatisfy { $0.allSatisfy { (0...1).contains($0) } } && values.last == [1, 1, 1, 1] }
                if ok { (samples, band) = (values, height); return }
            }
        }
        (samples, band) = ([], 0)
    }

    package struct Plan {
        package let fractions: [Double], rects: [CGRect], opacities: [Double]
        package let fade: (starts: [CGPoint], ends: [CGPoint])?
    }

    package func plan(anchor: CGPoint, shape: CGRect, duration: Double) -> Plan? {
        guard duration > 0, shape.width > 0, shape.height > 0 else { return nil }
        let corner = loomRustControls ? loom_menu_direction(anchor.x, anchor.y, .init(shape)) : nil
        let leading: Bool = corner.map { $0 & 1 != 0 } ?? (anchor.x <= shape.midX), upper: Bool = corner.map { $0 & 2 != 0 } ?? (anchor.y <= shape.midY)
        let count = frameCount(duration: duration)
        let frames = (0 ..< count).map { frame(at: $0, count: count, shape: shape, leading: leading, upper: upper) }
        let fades = band > 0 ? (0 ..< count).map { fade(at: $0, upper: upper) } : []
        return Plan(fractions: frames.map { $0.fraction }, rects: frames.map { $0.rect }, opacities: frames.map { $0.opacity },
                    fade: fades.isEmpty ? nil : (fades.map { $0.start }, fades.map { $0.end }))
    }

    package func frameCount(duration: Double) -> Int {
        loomRustControls ? loom_menu_frames(duration, samples.count) : samples.isEmpty ? max(2, Int(ceil(duration * 120)) + 1) : samples.count
    }

    package func frame(at index: Int, count: Int, shape: CGRect, leading: Bool, upper: Bool) -> (fraction: Double, rect: CGRect, opacity: Double) {
        let sample = samples.isEmpty ? nil : samples[index]
        if loomRustControls {
            let frame = loom_menu_reveal(index, count, .init(shape), leading, upper, sample != nil, sample.map { .init(x: $0[0], y: $0[1], width: $0[2], height: $0[3]) } ?? .init())
            return (frame.fraction, CGRect(x: frame.rect.x, y: frame.rect.y, width: frame.rect.width, height: frame.rect.height), frame.opacity)
        }
        let fraction = Double(index) / Double(count - 1)
        let width = shape.width * CGFloat(sample?[0] ?? (0.5 + 0.5 * Self.unfold(fraction, within: 0.6)))
        let height = shape.height * CGFloat(sample?[1] ?? (0.3 + 0.7 * Self.unfold(fraction, within: 0.9)))
        let rect = CGRect(x: leading ? shape.minX : shape.maxX - width, y: upper ? shape.minY : shape.maxY - height,
                          width: width, height: height)
        return (fraction, rect, sample?[2] ?? Self.unfold(fraction, within: 0.3))
    }

    package func fade(at index: Int, upper: Bool) -> (start: CGPoint, end: CGPoint) {
        let position = samples[index][3]
        if loomRustControls {
            let f = loom_menu_fade(position, upper, band)
            return (CGPoint(x: f.x, y: f.y), CGPoint(x: f.width, y: f.height))
        }
        let start = upper ? position : 1 - position
        return (CGPoint(x: 0.5, y: start), CGPoint(x: 0.5, y: upper ? start + band : start - band))
    }

    package static func unfold(_ fraction: Double, within share: Double) -> Double {
        if loomRustControls { return loom_menu_unfold(fraction, share) }
        guard fraction < share else { return 1 }
        let t = fraction / share - 1
        return (1 - t * t).squareRoot()
    }
}
