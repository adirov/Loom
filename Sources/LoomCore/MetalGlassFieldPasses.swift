import Foundation

public extension MetalGlassPathSDF {
    static func distances(side: Double, dark: Bool) -> (zero: Double, one: Double) { (margin(m: side, dark: dark), -side / 2) }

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
    public enum Image: Equatable, Sendable {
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
        var passes: [Pass]
        if let outline = MetalGlassPathSDF.exactSegments(steps, width: width, height: height) {
            floods = false
            images = [.distance, .across, .blurred]
            passes = [.exact(outline)]
        } else {
            floods = true
            images = [.distance, .seeds, .spareSeeds, .across, .blurred]
            var from = Image.seeds, to = Image.spareSeeds
            passes = [.edges(into: from)]
            for jump in MetalGlassPathSDF.jumps(width: width, height: height) {
                passes.append(.jump(jump, from: from, into: to))
                swap(&from, &to)
            }
            passes.append(.nearest(from: from))
        }
        let sigma = Float(MetalGlassPathSDF.normalSigmaPixels)
        passes += [.blur([1, 0, sigma], from: .distance, into: .across), .blur([0, 1, sigma], from: .across, into: .blurred), .gradients]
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
        sigma = Float(blur * scale)
        guard sigma >= 0.5 else { return nil }
        stride = max(1, sigma * 3 / Float(Self.reach))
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
        func pixels(_ r: CGRect) -> (width: Int, height: Int)? {
            guard MetalGlassPathSDF.usable([Double(r.origin.x), Double(r.origin.y + r.size.height)]) else { return nil }
            return MetalGlassPathSDF.pixelSize(width: Double(r.size.width), height: Double(r.size.height), scale: scale)
        }
        guard !members.isEmpty, let size = pixels(rect) else { return nil }
        var parts: [Part] = []
        parts.reserveCapacity(members.count)
        var side = Double.infinity
        for (r, shape) in members {
            guard let own = pixels(r) else { return nil }
            side = min(side, Double(min(shape.width, shape.height)))
            let x = Double(r.origin.x - rect.origin.x) * scale
            let y = Double(rect.origin.y + rect.size.height - r.origin.y - r.size.height) * scale
            parts.append(Part(width: own.width, height: own.height, from: parts.count % 2, into: 1 - parts.count % 2,
                              parameters: [Float(x.rounded()), Float(y.rounded()), Float(smoothness), Float(clamp)]))
        }
        (width, height) = size
        self.clamp = clamp
        depth = side / 2
        self.parts = parts
    }
}
