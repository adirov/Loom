import CLoomBridge
import LoomBridge
import Foundation
import LoomCoreAnimation

public struct LoomCounterRoll {
    public struct Line: Equatable {
        public let segments: [LoomCounterText.Segment]
        fileprivate let edges: [Double]
        public var offsets: [Double] { Array(edges.dropLast()) }
        public var advances: [Double] { zip(edges.dropFirst(), edges).map { $0 - $1 } }
        fileprivate var input: LoomRollLine { .init(width: width, origin: origin, last: edges[segments.count]) }
        public let width: Double
        public let origin: Double

        public init?(segments: [LoomCounterText.Segment], edges: [Double], width: Double, origin: Double) {
            guard edges.count == segments.count + 1 else { return nil }
            self.segments = segments
            self.edges = edges
            self.width = width
            self.origin = origin
        }
    }

    public struct Glyph {
        public let text: String
        public let x: Double
        public let advance: Double
        public let pose: LoomContentPose
    }

    package struct Plan {
        package struct Glyph: Equatable {
            package let segment: LoomCounterText.Segment
            package var position: CGPoint
            package var animates: Bool

            package init(segment: LoomCounterText.Segment, position: CGPoint, animates: Bool = false) {
                self.segment = segment
                self.position = position
                self.animates = animates
            }
        }

        package enum Step: Equatable {
            case keep(Int)
            case revive(Int, replacing: Int?)
            case enter(replacing: Int?)
        }

        package let direction: Double
        package let removed: [Int]
        package let steps: [Step]

        package init(from old: [Glyph], leaving: [Glyph], to next: [Glyph], animated: Bool, reversed: Bool) {
            var input = Input(count: old.count + leaving.count + next.count)
            for group in [old, leaving, next] {
                for g in group { input.add(g.segment, g.position.x, g.position.y, g.animates) }
            }
            var output = [LoomRollStep](repeating: .init(), count: old.count + next.count)
            let result = loom_counter_plan(input.parts, input.parts.count, input.bytes, input.bytes.count,
                                           old.count, leaving.count, animated, reversed, &output, output.count)
            direction = result.direction
            removed = output.dropFirst(next.count).prefix(result.removed).map(\.index)
            steps = output.prefix(next.count).map {
                let replaced = $0.replaced < 0 ? nil : $0.replaced
                switch $0.kind {
                case 0: return .keep($0.index)
                case 1: return .revive($0.index, replacing: replaced)
                default: return .enter(replacing: replaced)
                }
            }
        }
    }

    private struct Input {
        var parts = [LoomRollPart]()
        var bytes = [UInt8]()

        init(count: Int) {
            parts.reserveCapacity(count)
            bytes.reserveCapacity(count)
        }

        mutating func add(_ segment: LoomCounterText.Segment, _ x: Double, _ y: Double = 0, _ animates: Bool = false) {
            bytes.append(contentsOf: segment.text.utf8)
            parts.append(.init(end: bytes.count, x: x, y: y, numeric: segment.numeric ? 1 : 0,
                               separator: segment.decimalSeparator ? 1 : 0, animates: animates ? 1 : 0))
        }

        mutating func add(_ line: Line) {
            for i in line.segments.indices { add(line.segments[i], line.edges[i]) }
        }
    }

    public static let timing = LoomAnimationTiming(kind: .bezier(0.3, 0, 0.2, 1), duration: 0.42, delay: 0)

    private var initial: Line?
    private var state: LoomBridgeObject?
    private var count = 0, bytes = 0
    private var end = -Double.infinity

    public init(_ line: Line) { initial = line }

    package static func slide(from old: Double, to new: Double, widest: Double) -> Double? {
        let distance = loom_counter_slide(old, new, widest)
        return distance == 0 ? nil : distance
    }

    public func isRunning(at time: Double) -> Bool { time < end }

    public func glyphs(at time: Double) -> [Glyph] {
        if let line = initial {
            return line.segments.indices.map { i in
                Glyph(text: line.segments[i].text, x: line.edges[i], advance: line.edges[i + 1] - line.edges[i], pose: .rest)
            }
        }
        guard let state, count > 0 else { return [] }
        var output = [LoomRollGlyph](repeating: .init(), count: count)
        var text = [UInt8](repeating: 0, count: bytes)
        let n = state.use { loom_counter_glyphs($0, time, &output, count, &text, bytes) }
        var start = 0
        return output.prefix(n).map { g in
            defer { start = g.end }
            return Glyph(text: String(decoding: text[start..<g.end], as: UTF8.self), x: g.x, advance: g.advance,
                         pose: .init(offset: g.offset, scale: g.scale, opacity: g.opacity))
        }
    }

    public mutating func change(to next: Line, reversed: Bool, at time: Double) {
        let split = initial?.segments.count ?? 0
        var input = Input(count: split + next.segments.count)
        if let initial { input.add(initial) }
        input.add(next)
        let result = withExtendedLifetime(state) {
            loom_counter_change(state?.id ?? 0, input.parts, input.parts.count, input.bytes, input.bytes.count,
                                split, initial?.input ?? .init(), next.input, reversed, time)
        }
        guard let updated = try? LoomBridgeObject(result.state) else { return }
        initial = nil
        state = updated
        count = result.state.length
        bytes = result.bytes
        end = result.end
    }
}
