import CLoomBridge
import Foundation
import LoomGeometry

private extension CGRect {
    var vectorRect: LoomVectorRect { LoomVectorRect(x: origin.x, y: origin.y, width: size.width, height: size.height) }
}

public enum LoomTextPathLayout {
    public static let maxClusters = 2000
    public static let maxPhysicsLetters = 4000
    public static let animationKey = "loom.alongPath"
    public static let rotationAnimationKey = "loom.alongPath.rotation"

    public struct PenKey: Hashable {
        public let line: Int
        public let location: Int

        public init(line: Int, location: Int) {
            self.line = line
            self.location = location
        }
    }

    public struct Pen: Equatable {
        public let x: CGFloat
        public let advance: CGFloat
        public let lineStart: CGFloat

        public init(x: CGFloat, advance: CGFloat, lineStart: CGFloat) {
            self.x = x
            self.advance = advance
            self.lineStart = lineStart
        }
    }

    public struct GlyphInput: Equatable {
        public let line: Int
        public let location: Int
        public let frame: CGRect
        public let origin: CGPoint

        public init(line: Int, location: Int, frame: CGRect, origin: CGPoint) {
            self.line = line
            self.location = location
            self.frame = frame
            self.origin = origin
        }
    }

    public struct ClusterLayout: Equatable {
        public let glyphIndex: Int
        public let copy: Int
        public let center: CGPoint
        public let anchorPoint: CGPoint
        public let distance: CGFloat
    }

    public struct ClusterSpec: Equatable {
        public let distance: CGFloat
        public let copy: Int

        public init(distance: CGFloat, copy: Int) {
            self.distance = distance
            self.copy = copy
        }
    }

    public struct StaticPlacement: Equatable {
        public let point: CGPoint
        public let angle: CGFloat
    }

    public struct AnimationPlan: Equatable {
        public let steps: Int
        public let duration: Double
        public let points: [CGPoint]
        public let angles: [Double]
        public let keyTimes: [Double]
        public let timeOffsets: [Double]
    }

    public struct PlacementPlan: Equatable {
        public let carried: CGFloat
        public let placements: [StaticPlacement]
        public let animation: AnimationPlan?
    }

    public static func clusterLayouts(lineCount: Int, boxHeight: CGFloat, atlasOrigin: CGPoint, pens: [PenKey: Pen], glyphs: [GlyphInput], centered: Bool, copies: Int, tracking: CGFloat) -> [ClusterLayout] {
        guard copies > 0, !glyphs.isEmpty, !pens.isEmpty else { return [] }
        let box = LoomVectorTextBox(lines: Int64(lineCount), height: boxHeight, origin: (atlasOrigin.x, atlasOrigin.y), is_centered: centered)
        let keys = pens.map { LoomVectorPen(line: Int64($0.key.line), location: Int64($0.key.location), x: $0.value.x,
                                            advance: $0.value.advance, line_start: $0.value.lineStart) }
        let inputs = glyphs.map { LoomVectorGlyph(line: Int64($0.line), location: Int64($0.location), frame: $0.frame.vectorRect,
                                                 origin: ($0.origin.x, $0.origin.y)) }
        var layouts = [LoomVectorLayout](repeating: .init(), count: glyphs.count)
        let count = loom_vector_layouts(box, keys, keys.count, inputs, inputs.count, tracking, &layouts, layouts.count)
        guard count > 0, count <= Int.max / copies else { return [] }
        var result: [ClusterLayout] = []
        result.reserveCapacity(count * copies)
        for copy in 0..<copies {
            for item in layouts.prefix(count) {
                result.append(ClusterLayout(glyphIndex: item.glyph, copy: copy, center: CGPoint(x: item.center.0, y: item.center.1),
                                            anchorPoint: CGPoint(x: item.anchor.0, y: item.anchor.1), distance: item.distance))
            }
        }
        return result
    }

    public static func animationSteps(pathLength: CGFloat) -> Int {
        guard pathLength > 0 else { return 8 }
        guard pathLength.isFinite else { return 4096 }
        return Int(max(8, min(4096, (pathLength / 2).rounded(.up))))
    }

    public struct State: Equatable {
        public private(set) var placed: LoomTextPathSpec?
        public private(set) var carried: CGFloat = 0
        public private(set) var animatedFrom: Double?

        public init() {}

        public func travelled(spec: LoomTextPathSpec, now: Double) -> CGFloat? {
            guard placed == spec, spec.speed > 0, let from = animatedFrom else { return nil }
            return carried + CGFloat(now - from) * spec.speed
        }

        public mutating func place(spec: LoomTextPathSpec, bounds: CGRect, animate: Bool, carried incomingCarried: CGFloat, now: @autoclosure () -> Double, clusters: [ClusterSpec]) -> PlacementPlan? {
            guard placed != spec else { return nil }
            let path = LoomRoundedRectPath(rect: spec.rect ?? CGRect(origin: .zero, size: bounds.size), radius: spec.radius)
            let moving = animate && spec.speed > 0 && path.length > 0
            let steps = moving ? animationSteps(pathLength: path.length) : 0
            let input = LoomVectorTextPath(rect: path.rect.vectorRect, radius: spec.radius, offset: spec.offset,
                                           speed: spec.speed, inset: spec.inset, copies: Int64(spec.copies))
            let letters = clusters.map { LoomVectorCluster(distance: $0.distance, copy: Int64($0.copy)) }
            var samples = [LoomVectorSample](repeating: .init(), count: letters.count + (moving ? steps + 1 : 0))
            let plan = loom_vector_plan(input, letters, letters.count, moving, incomingCarried, &samples, samples.count)
            guard plan.state == LOOM_BRIDGE_DONE else { return nil }
            placed = spec
            carried = plan.carried
            animatedFrom = nil
            let places = samples.prefix(letters.count)
            let placements = places.map { StaticPlacement(point: CGPoint(x: $0.point.0, y: $0.point.1), angle: $0.angle) }
            var animation: AnimationPlan?
            if moving {
                let frames = samples.dropFirst(letters.count)
                let points = frames.map { CGPoint(x: $0.point.0, y: $0.point.1) }
                let angles = frames.map { $0.angle }, times = frames.map { $0.time }
                animatedFrom = now()
                animation = AnimationPlan(steps: steps, duration: plan.duration, points: points, angles: angles,
                                          keyTimes: times, timeOffsets: places.map { $0.time })
            }
            return PlacementPlan(carried: self.carried, placements: placements, animation: animation)
        }
    }
}
