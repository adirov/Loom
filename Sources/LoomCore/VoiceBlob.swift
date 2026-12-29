import CLoomBridge
import Foundation

public struct LoomVoiceBlobOutline: Equatable {
    public struct Curve: Equatable {
        public let control1, control2, end: CGPoint
    }

    public let start: CGPoint
    public let curves: [Curve]

    init(_ values: ArraySlice<Double>) {
        func point(_ i: Int) -> CGPoint { CGPoint(x: values[i], y: values[i + 1]) }
        start = values.isEmpty ? .zero : point(values.endIndex - 2)
        curves = stride(from: values.startIndex, to: values.endIndex, by: 6).map {
            Curve(control1: point($0), control2: point($0 + 2), end: point($0 + 4))
        }
    }
}

public enum LoomVoiceBlobGeometry {
    public static func lerp(_ a: [CGPoint], _ b: [CGPoint], _ t: CGFloat) -> [CGPoint] {
        zip(a, b).map { p, q in CGPoint(x: p.x + (q.x - p.x) * t, y: p.y + (q.y - p.y) * t) }
    }

    public static func outline(_ points: [CGPoint]) -> LoomVoiceBlobOutline {
        guard !points.isEmpty else { return LoomVoiceBlobOutline([]) }
        let input = points.flatMap { [Double($0.x), Double($0.y)] }
        var output = [Double](repeating: 0, count: points.count * 6)
        guard loom_radial_frames(LOOM_RADIAL_VOICE_OUTLINE, 0, input, input.count, &output, output.count) == LOOM_BRIDGE_DONE else {
            return LoomVoiceBlobOutline([])
        }
        return LoomVoiceBlobOutline(output[...])
    }
}

package final class VoiceBlob {
    static let frame = 1.0 / 60
    private var input = [Double](repeating: .nan, count: Int(LOOM_VOICE_INPUTS))
    private var output = [Double](repeating: 0, count: Int(LOOM_VOICE_FRAME))
    private var ranges = Value.null

    package init(serial: UInt64) {
        input[0] = 0
        input[1] = Double(bitPattern: serial)
    }

    deinit {
        if input[0].bitPattern != 0 { _ = loom_bridge_free(input[0].bitPattern) }
    }

    package var reach: Double { output[1] }
    package var wake: Double { output[2] }
    package var circle: Double { output[3] }

    package func update(level: Double, max: Double, animated: Bool, ranges: Value, size: CGSize, reduceMotion: Bool, at time: Double) -> Bool {
        input[2] = Double(size.width)
        input[3] = Double(size.height)
        input[4] = level
        input[5] = max
        input[6] = animated ? 1 : 0
        input[7] = reduceMotion ? 1 : 0
        if ranges != self.ranges {
            self.ranges = ranges
            let list = ranges.asList ?? []
            for i in 0..<3 {
                let pair = list.count == 3 ? list[i].asList ?? [] : []
                input[8 + i * 2] = pair.first?.asDouble ?? .nan
                input[9 + i * 2] = pair.dropFirst().first?.asDouble ?? .nan
            }
        }
        return sample(time)
    }

    func sample(_ time: Double) -> Bool {
        guard loom_radial_frames(LOOM_RADIAL_VOICE, time, input, input.count, &output, output.count) == LOOM_BRIDGE_DONE else { return false }
        input[0] = output[0]
        return true
    }

    package func waves(_ draw: (Double, Double, ArraySlice<Double>) -> Void) {
        let length = Int(LOOM_VOICE_WAVE)
        for i in [4, 4 + length] where output[i] > 0 {
            draw(output[i], output[i + 1], output[(i + 2)..<(i + length)])
        }
    }
}
