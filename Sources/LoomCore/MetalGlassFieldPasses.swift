import CLoomBridge
import Foundation

public extension MetalGlassPathSDF {
    static func distances(side: Double, dark: Bool) -> (zero: Double, one: Double) { (margin(m: side, dark: dark), -side / 2) }

    package static func buildable(_ steps: [Step], width: Int, height: Int, scale: Double) -> Bool {
        let data = words(steps)
        return loom_glass_field_buildable(data, data.count, Int64(width), Int64(height), scale)
    }

    internal static func needsFlood(_ steps: [Step], width: Int, height: Int) -> Bool {
        let data = words(steps)
        return !loom_glass_field_exact(data, data.count, Int64(width), Int64(height))
    }

    static func exactSegments(_ steps: [Step], width: Int, height: Int) -> [Float]? {
        guard let outline = segments(steps), affordable(width: width, height: height, segments: outline.count / 4) else { return nil }
        return outline
    }

    static func roundedParameters(_ element: MetalGlassElement, in rect: CGRect, pixel: Float) -> [Float] {
        let a = MetalGlassPacker.sdfArgs(element)
        let x = Double(rect.origin.x) - element.frame[0] - element.frame[2] / 2
        let y = Double(rect.origin.y + rect.size.height) - element.frame[1] - element.frame[3] / 2
        return [Float(x), Float(y), pixel, 0] + a.arg + a.arg2
    }
}

public struct MetalGlassFieldPasses: Equatable, Sendable {
    public enum Image: UInt8, Sendable {
        case distance, seeds, spareSeeds, across, blurred
    }

    public enum Pass: Equatable, Sendable {
        case exact([Float])
        case edges(into: Image)
        case jump(Int, from: Image, into: Image)
        case nearest(from: Image)
        case blur([Float], from: Image, into: Image)
        case gradients
    }

    public let floods: Bool
    public let images: [Image]
    public let passes: [Pass]

    public init(steps: [MetalGlassPathSDF.Step], width: Int, height: Int) {
        let data = MetalGlassPathSDF.words(steps)
        var stages = [LoomGlassFieldStage](repeating: LoomGlassFieldStage(), count: Int64.bitWidth + 10)
        let answer = loom_glass_field_schedule(data, data.count, Int64(width), Int64(height), &stages, stages.count)
        let outline = MetalGlassPathSDF.values(answer)
        if answer.state != LOOM_BRIDGE_DONE || (answer.length > 0 && outline == nil) {
            _ = loom_glass_field_schedule([0], 1, Int64(width), Int64(height), &stages, stages.count)
        }
        var images: [Image] = [], passes: [Pass] = []
        for stage in stages {
            if stage.kind == 0 { break }
            let source = Image(rawValue: stage.source) ?? .distance
            let target = Image(rawValue: stage.target) ?? .distance
            switch stage.kind {
            case 1: images.append(target)
            case 2: if let outline { passes.append(.exact(outline)) }
            case 3: passes.append(.edges(into: target))
            case 4: passes.append(.jump(Int(stage.jump), from: source, into: target))
            case 5: passes.append(.nearest(from: source))
            case 6:
                let (x, y, sigma) = stage.parameters
                passes.append(.blur([x, y, sigma], from: source, into: target))
            case 7: passes.append(.gradients)
            default: break
            }
        }
        floods = outline == nil
        self.images = images
        self.passes = passes
    }

    public func index(_ image: Image) -> Int { images.firstIndex(of: image) ?? 0 }
}

public struct MetalGlassFieldSoften: Equatable, Sendable {
    public static let reach = 16
    public static let normalStep: Float = 2

    public let sigma: Float
    public let stride: Float

    public init?(blur: Double, scale: Double) {
        let plan = loom_glass_field_blur(blur, scale)
        guard plan.stride > 0 else { return nil }
        (sigma, stride) = (plan.sigma, plan.stride)
    }

    public func parameters(horizontal: Bool) -> [Float] {
        [horizontal ? 1 : 0, horizontal ? 0 : 1, sigma, stride, Float(Self.reach)]
    }
}

public struct MetalGlassFieldUnion: Equatable, Sendable {
    public struct Part: Equatable, Sendable {
        public let width: Int
        public let height: Int
        public let from: Int
        public let into: Int
        public let parameters: [Float]
    }

    public let width: Int
    public let height: Int
    public let clamp: Double
    public let depth: Double
    public let parts: [Part]

    public var distances: (zero: Double, one: Double) { (clamp, -depth) }
    public var result: Int { parts.count % 2 }

    public init?(_ members: [(rect: CGRect, shape: CGSize)], rect: CGRect, smoothness: Double, clamp: Double, scale: Double) {
        let input = members.map { LoomGlassFieldMember(rect: LoomGlassFieldRect($0.rect), width: Double($0.shape.width), height: Double($0.shape.height)) }
        var output = [LoomGlassFieldPart](repeating: LoomGlassFieldPart(), count: input.count)
        let plan = loom_glass_field_union(input, input.count, LoomGlassFieldRect(rect), smoothness, clamp, scale, &output, output.count)
        guard plan.width > 0 else { return nil }
        (width, height, depth) = (plan.width, plan.height, plan.depth)
        self.clamp = clamp
        parts = output.map {
            let (x, y, smoothness, clamp) = $0.parameters
            return Part(width: $0.width, height: $0.height, from: $0.from, into: $0.into, parameters: [x, y, smoothness, clamp])
        }
    }
}
