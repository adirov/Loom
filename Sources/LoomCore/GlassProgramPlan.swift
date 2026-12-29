import CLoomBridge
import Foundation

public struct MetalGlassPlan: Equatable {
    public var root: MetalGlassScene
    public var scene: MetalGlassScene
    public var pyramid: MetalGlassPyramidPlan
    public var geometry: MetalGlassCapture
    public var canvas: [Double]
    public var originPixels: [Int]
    public var rootPixels: [Int]
    public var width: Int
    public var height: Int

    public init(root: MetalGlassScene, scene: MetalGlassScene, pyramid: MetalGlassPyramidPlan, geometry: MetalGlassCapture, canvas: [Double],
                originPixels: [Int], rootPixels: [Int], width: Int, height: Int) {
        self.root = root
        self.scene = scene
        self.pyramid = pyramid
        self.geometry = geometry
        self.canvas = canvas
        self.originPixels = originPixels
        self.rootPixels = rootPixels
        self.width = width
        self.height = height
    }

    public init?(scene: MetalGlassScene, pad: Double) {
        let k = scene.scale
        let pyramid = MetalGlassPyramidPlan(scene: scene)
        let u = scene.unionFrame
        let m = scene.marginWidth + pad
        let x0 = max(0, Int(((u[0] - m) * k).rounded(.down)) & ~1), y0 = max(0, Int(((u[1] - m) * k).rounded(.down)) & ~1)
        let x1 = min(Int((scene.canvas[0] * k).rounded()), Int(((u[0] + u[2] + m) * k).rounded(.up)))
        let y1 = min(Int((scene.canvas[1] * k).rounded()), Int(((u[1] + u[3] + m) * k).rounded(.up)))
        let width = x1 - x0, height = y1 - y0
        guard width > 0, height > 0, width <= 8192, height <= 8192, width * height <= 16_777_216 else { return nil }
        let ox = Double(x0) / k, oy = Double(y0) / k
        var geometry = pyramid.geometry
        geometry.originPoints = [geometry.originPoints[0] - ox, geometry.originPoints[1] - oy]
        let local = scene.offset(by: ox, oy, canvas: [Double(width) / k, Double(height) / k])
        self.init(root: scene, scene: local, pyramid: pyramid, geometry: geometry,
                  canvas: [ox, oy, Double(width) / k, Double(height) / k], originPixels: [x0, y0],
                  rootPixels: [Int((scene.canvas[0] * k).rounded()), Int((scene.canvas[1] * k).rounded())], width: width, height: height)
    }

    public init(scene: MetalGlassScene, sharingCanvas canvas: [Double], originPixels: [Int], rootPixels: [Int], width: Int, height: Int) {
        let pyramid = MetalGlassPyramidPlan(scene: scene)
        let ox = canvas[0], oy = canvas[1]
        var geometry = pyramid.geometry
        geometry.originPoints = [geometry.originPoints[0] - ox, geometry.originPoints[1] - oy]
        let local = scene.offset(by: ox, oy, canvas: [canvas[2], canvas[3]])
        self.init(root: scene, scene: local, pyramid: pyramid, geometry: geometry, canvas: canvas, originPixels: originPixels,
                  rootPixels: rootPixels, width: width, height: height)
    }

    public func sharing(_ scene: MetalGlassScene) -> MetalGlassPlan {
        MetalGlassPlan(scene: scene, sharingCanvas: canvas, originPixels: originPixels, rootPixels: rootPixels, width: width, height: height)
    }

    public func rootRect(_ r: [Double]) -> [Double] { [r[0] + canvas[0], r[1] + canvas[1], r[2], r[3]] }

    public func contentRect(glass f: [Double]) -> [Double] {
        let k = root.scale
        let px = [(f[0] - canvas[0]) * k, (f[1] - canvas[1]) * k, f[2] * k, f[3] * k]
        let o = MetalGlassForeground.contentOffscreen(glassPixels: px)
        return [Double(o[0]) / k, Double(o[1]) / k, Double(o[2]) / k, Double(o[3]) / k]
    }
}

public struct MetalGlassGroupLayout {
    public var clamp: Double
    public var rects: [[Double]]
    public var rect: [Double]

    public init(boxes: [[Double]], spacing: Double, dark: Bool) {
        let input = boxes.map { LoomGlassFieldRect($0) }
        var output = [LoomGlassFieldRect](repeating: LoomGlassFieldRect(), count: boxes.count)
        let group = loom_glass_field_layout(input, input.count, spacing, dark, &output, output.count)
        clamp = group.clamp
        rect = group.rect.box
        rects = output.map(\.box)
    }
}

extension MetalGlassScene {
    public mutating func tuneGroup(innerMinimum m: Double) {
        guard inputs.numbers[.innerRefractionAmount] != nil else { return }
        inputs.numbers[.innerRefractionAmount] = -min(60, m / 2)
        inputs.numbers[.innerRefractionHeight] = min(20, m / 4)
    }
}

extension MetalGlassControlScenes {
    public static func platter(_ size: MetalGlassSegmentSize, dark: Bool, key: Bool) -> MetalGlassScene? {
        scene("\(size.rawValue)_\(dark ? "dark" : "light")_\(key ? "key" : "nonkey")")
    }

    public static func lens(frame: CGRect, canvas: [Double], scale: Double) -> MetalGlassScene? {
        guard var s = scene("lens") else { return nil }
        let h = Double(frame.height), r = h / 2
        s.canvas = canvas
        s.scale = scale
        s.elements = [MetalGlassElement(frame: [Double(frame.minX), Double(frame.minY), Double(frame.width), h], cornerRadius: r, continuous: true, gradientOvalization: 0)]
        s.inputs.numbers[.innerRefractionAmount] = -0.15 * h
        s.inputs.numbers[.innerRefractionHeight] = 0.10 * h
        s.inputs.numbers[.shadowAmount] = 0.25 * h
        if var f = s.foreground {
            f.aberrationAmount = -h / 19
            f.aberrationOffset = r / 0.9
            f.edgeStart = -0.4 * r
            if f.aberrationHeight == 0 { f.aberrationHeight = 1e-3 }
            if f.refractionHeight == 0 { f.refractionHeight = 1e-3 }
            s.foreground = f
        }
        return s
    }
}
