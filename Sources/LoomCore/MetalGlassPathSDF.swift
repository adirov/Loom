import CLoomBridge
import Foundation
import LoomBridge

extension LoomGlassFieldRect {
    init(_ box: [Double]) {
        self.init(x: box[0], y: box[1], width: box[2], height: box[3])
    }

    init(_ r: CGRect) {
        self.init(x: Double(r.origin.x), y: Double(r.origin.y), width: Double(r.size.width), height: Double(r.size.height))
    }

    var box: [Double] { [x, y, width, height] }
}

public enum MetalGlassPathSDF {
    public static let normalSigmaPixels = 3.2
    public static let threshold: Float = 0.5

    public static let marginTable: [(t: Double, margin: Double)] = (0..<9).map {
        let v = loom_glass_margin_entry(false, $0)
        return (v.x, v.margin)
    }

    public static let darkMarginTable: [(m: Double, margin: Double)] = (0..<22).map {
        let v = loom_glass_margin_entry(true, $0)
        return (v.x, v.margin)
    }

    public static func margin(m: Double, dark: Bool = false) -> Double { loom_glass_margin(m, dark) }

    public static func imageRect(box: [Double], dark: Bool = false) -> [Double] {
        loom_glass_image_rect(LoomGlassFieldRect(box), dark).box
    }

    public static func groupClamp(m: Double, spacing: Double, dark: Bool = false) -> Double { loom_glass_group_clamp(m, spacing, dark) }

    public static func groupImageRect(box: [Double], m: Double, spacing: Double, dark: Bool = false) -> [Double] {
        loom_glass_group_image_rect(LoomGlassFieldRect(box), m, spacing, dark).box
    }

    public enum Step: Equatable {
        case move([Double])
        case line([Double])
        case quad([Double], [Double])
        case cubic([Double], [Double], [Double])
        case close
    }

    public static let segmentLimit = 2048
    public static let coordinateLimit = 1e6
    public static let workLimit = 200_000_000
    public static let elementLimit = 1 << 15
    public static let analysisSegmentLimit = 1 << 14
    public static let intersectionLimit = 1000
    public static let pairLimit = 1_000_000
    public static let cachedFields = 16
    public static let cachedFieldPixels = 1 << 24

    static func words(_ steps: [Step]) -> [UInt64] {
        var data = GlassProgramWords()
        data.path(steps)
        return data.words
    }

    public static func fillable(_ steps: [Step], scale: Double) -> Bool {
        let data = words(steps)
        return loom_glass_fillable(data, data.count, scale)
    }

    public static func intersections(_ s: [Float], stoppingAt limit: Int) -> Int? {
        guard s.count >= 4 else { return 0 }
        let found = loom_glass_crossings(s, s.count, max(0, limit))
        return found < 0 ? nil : found
    }

    public static func usable(_ values: [Double]) -> Bool { values.allSatisfy { abs($0) <= coordinateLimit } }

    public static func pixelSize(width: Double, height: Double, scale: Double) -> (width: Int, height: Int)? {
        let size = loom_glass_field_size(width, height, scale)
        return size.width > 0 ? (size.width, size.height) : nil
    }

    public static func affordable(width: Int, height: Int, segments: Int) -> Bool {
        loom_glass_affordable(Int64(width), Int64(height), Int64(segments))
    }

    static func values(_ answer: LoomBridgeAnswer) -> [Float]? {
        guard answer.length > 0, let held = try? LoomBridgeObject(answer) else { return nil }
        var values = [Float](repeating: 0, count: answer.length)
        guard held.use({ loom_glass_segments_read($0, &values, answer.length) }) else { return nil }
        return values
    }

    public static func segments(_ steps: [Step], tolerance: Double = 0.02, limit: Int = segmentLimit) -> [Float]? {
        guard limit > 0 else { return nil }
        let data = words(steps)
        return values(loom_glass_segments(data, data.count, tolerance, limit))
    }

    public static func jumps(width: Int, height: Int) -> [Int] {
        var jumps = [Int64](repeating: 0, count: Int64.bitWidth)
        let count = loom_glass_jumps(Int64(width), Int64(height), &jumps, jumps.count)
        return jumps.prefix(count).map { Int($0) }
    }

    public static func halves(_ v: [Float]) -> [UInt8] {
        var bytes = [UInt8](repeating: 0, count: v.count * 2)
        guard loom_glass_halves(v, v.count, &bytes, bytes.count) == LOOM_BRIDGE_DONE else { return [] }
        return bytes
    }

    public static func halfBits(_ x: Float) -> UInt16 { loom_glass_half_bits(x) }
}
