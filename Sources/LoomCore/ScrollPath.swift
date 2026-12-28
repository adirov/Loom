import CLoomBridge
import Foundation
import LoomGeometry

public struct LoomScrollPath: Equatable {
    public struct Pose: Equatable { public var x: CGFloat = 0, y: CGFloat = 0, scale: CGFloat = 1, opacity: CGFloat = 1 }

    public struct Change: Equatable {
        public let move: CGPoint, scale: CGFloat, opacity: CGFloat?

        init(from base: Pose, to shown: Pose) {
            move = CGPoint(x: shown.x - base.x, y: shown.y - base.y)
            (scale, opacity) = (base.scale > 0 ? shown.scale / base.scale : 1, shown.opacity == base.opacity ? nil : shown.opacity)
        }

        public func carrying(_ pose: CGAffineTransform, about corner: CGPoint) -> CGAffineTransform {
            CGAffineTransform(a: scale, b: 0, c: 0, d: scale, tx: corner.x * (1 - scale), ty: corner.y * (1 - scale))
                .concatenating(pose).concatenating(CGAffineTransform(translationX: move.x, y: move.y))
        }
    }

    public struct Track: Equatable { public let times: [TimeInterval], moves: [CGPoint], scales: [CGFloat]?, opacities: [CGFloat]? }

    public let offset: CGFloat, stops: [CGFloat], poses: [Pose], isMirrored: Bool

    public init?(_ element: Element) { self.init(element.style.scrollPath, mirrored: element.mirroredInParent) }

    public init?(_ value: Value, mirrored: Bool = false) {
        guard case let .record(fields) = value, let offset = fields["offset"]?.asFiniteDouble,
              let stops = LoomScrollPath.numbers(fields["at"]), !stops.isEmpty,
              zip(stops, stops.dropFirst()).allSatisfy({ $0 < $1 }) else { return nil }
        var poses = [Pose](repeating: Pose(), count: stops.count)
        for (name, key) in [("x", \Pose.x), ("y", \Pose.y), ("scale", \Pose.scale), ("opacity", \Pose.opacity)] {
            guard let value = fields[name], value != .null else { continue }
            guard let list = LoomScrollPath.numbers(value), list.count == stops.count else { return nil }
            for index in list.indices { poses[index][keyPath: key] = list[index] }
        }
        if mirrored { for index in poses.indices { poses[index].x = -poses[index].x } }
        (self.offset, self.stops, self.poses, isMirrored) = (CGFloat(offset), stops, poses, mirrored)
    }

    public var fades: Bool { poses.contains { $0.opacity != poses[0].opacity } }

    public func corner(of size: CGSize) -> CGPoint { CGPoint(x: isMirrored ? size.width : 0, y: 0) }

    private static func numbers(_ value: Value?) -> [CGFloat]? {
        guard let list = value?.asList else { return nil }
        let numbers = list.compactMap { $0.asFiniteDouble.map { CGFloat($0) } }
        return numbers.count == list.count ? numbers : nil
    }

    private var samples: [Double] { zip(stops, poses).flatMap { stop, p in [Double(stop), Double(p.x), Double(p.y), Double(p.scale), Double(p.opacity)] } }

    public func pose(at offset: CGFloat) -> Pose {
        let data = samples, p = loom_path_at(data, data.count, offset)
        return Pose(x: p.x, y: p.y, scale: p.scale, opacity: p.opacity)
    }

    public func track(times: [TimeInterval], offsets: [CGFloat], origin: CGFloat, stepped: Bool) -> Track? {
        let way = LoomGlideFollow.keyframes(times: times, offsets: offsets, origin: origin, kinks: stepped ? [] : stops, base: 0) { $0 }
        guard way.times.count > 1 else { return nil }
        return ride(way.times, way.values)
    }

    public func rest(at offset: CGFloat) -> Track? {
        return ride([0, 1], [offset, offset])
    }

    public func change(at offset: CGFloat) -> Change? {
        let base = pose(at: self.offset), shown = pose(at: offset)
        return shown == base ? nil : Change(from: base, to: shown)
    }

    private func ride(_ times: [Double], _ offsets: [CGFloat]) -> Track? {
        let data = samples
        var frames = [LoomPathFrame](repeating: .init(), count: times.count)
        let run = loom_path_run(data, data.count, offset, times, offsets.map { Double($0) }, times.count, &frames)
        guard run.count > 0 else { return nil }
        let kept = frames.prefix(run.count)
        return Track(times: kept.map(\.time), moves: kept.map { CGPoint(x: $0.x, y: $0.y) },
                     scales: run.scales ? kept.map { CGFloat($0.scale) } : nil, opacities: run.fades ? kept.map { CGFloat($0.opacity) } : nil)
    }

    private func track(times: [TimeInterval], poses shown: [Pose]) -> Track? {
        let base = pose(at: offset)
        guard shown.contains(where: { $0 != base }) else { return nil }
        let changes = shown.map { Change(from: base, to: $0) }
        return Track(times: times, moves: changes.map(\.move),
                     scales: changes.contains { $0.scale != 1 } ? changes.map(\.scale) : nil,
                     opacities: changes.contains { $0.opacity != nil } ? shown.map(\.opacity) : nil)
    }
}
