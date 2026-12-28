import Foundation

public extension CGRect {
    var glassBox: [Double] { [Double(minX), Double(minY), Double(width), Double(height)] }

    init(glassBox b: [Double]) {
        self.init(x: b[0], y: b[1], width: b[2], height: b[3])
    }
}

public struct GlassSceneLayout {
    public let look: MetalGlassLook
    public let smoothness: Double
    public let single: Bool
    private var frames: [(frame: [Double], cornerRadius: Double)] = []
    private var stretches: [CGSize] = []

    public init(look: MetalGlassLook, spacing: CGFloat, single: Bool) {
        self.look = look
        self.smoothness = spacing >= 0 ? Double(spacing) : 8
        self.single = single
    }

    public static func usable(_ frame: CGRect) -> Bool {
        frame.width >= 1 && frame.height >= 1 &&
            MetalGlassPathSDF.usable([Double(frame.minX), Double(frame.minY), Double(frame.maxX), Double(frame.maxY)])
    }

    public static func radius(_ radius: CGFloat, in frame: CGRect) -> CGFloat {
        max(0, min(radius, min(frame.width, frame.height) / 2))
    }

    public static func radius(_ radius: CGFloat, in frame: CGRect, stretch: CGSize) -> CGFloat {
        Self.radius(radius, in: CGRect(x: 0, y: 0, width: frame.width / stretch.width, height: frame.height / stretch.height))
    }

    public static func rounded(_ frame: CGRect, radius: CGFloat) -> MetalGlassElement {
        MetalGlassElement(frame: frame.glassBox, cornerRadius: Double(Self.radius(radius, in: frame)))
    }

    public mutating func add(_ frame: CGRect, radius: CGFloat = 0, stretch: CGSize = CGSize(width: 1, height: 1)) {
        frames.append((frame.glassBox, Double(Self.radius(radius, in: frame, stretch: stretch))))
        stretches.append(stretch)
    }

    public func merges(paths: Bool) -> Bool {
        !single && (paths || look.outlineBlur != nil)
    }

    public func buildableGroup<Path>(_ boxes: [CGRect], paths: [(path: Path, box: CGRect)], check: (Path, CGRect) -> Bool) -> Bool {
        guard let first = boxes.first else { return true }
        let union = boxes.dropFirst().reduce(first) { $0.union($1) }
        let m = Double(min(union.width, union.height))
        return paths.allSatisfy { path, box in
            let rect = MetalGlassPathSDF.groupImageRect(box: box.glassBox, m: m, spacing: smoothness, dark: look.dark)
            return check(path, CGRect(glassBox: rect))
        }
    }

    public static func local(_ frame: CGRect, in shown: CGRect, bounds: CGRect) -> CGRect {
        let x = bounds.width / shown.width, y = bounds.height / shown.height
        return CGRect(x: bounds.minX + (frame.minX - shown.minX) * x, y: bounds.minY + (frame.minY - shown.minY) * y,
                      width: frame.width * x, height: frame.height * y)
    }

    public var union: CGRect {
        frames.reduce(CGRect.null) { $0.union(CGRect(glassBox: $1.frame)) }
    }

    public func plan(size: CGSize, scale: Double, gamma: Double, zoom: Double = 1, pressScale: Double, members: Int, clipPath: Bool = false, tabBar: Bool = false, groupLimit: Double = 4096) -> (core: MetalGlassPlan, group: MetalGlassGroupLayout?)? {
        guard !frames.isEmpty, size.width >= 1, size.height >= 1 else { return nil }
        var elements = frames
        var innerMin: Double?
        let grouped = members == frames.count && members > 1
        if grouped {
            for element in frames {
                let box = CGRect(glassBox: element.frame)
                innerMin = min(innerMin ?? .infinity, Double(min(box.width, box.height)))
            }
            elements = [(union.glassBox, 0)]
        }
        var scene = look.recipe(smoothness: smoothness).scene(canvas: [Double(size.width), Double(size.height)], scale: scale,
                                                              elements: elements, layerScale: single ? pressScale : 1)
        scene.scale *= zoom
        if !grouped { for (index, stretch) in stretches.enumerated() { scene.elements[index].stretch = stretch } }
        scene.renderOptions.targetGamma = gamma
        if let share = look.flatten, share > 0 { scene.flatten(Double(share)) }
        if let share = look.clarity, share > 0 {
            scene.inputs["BackdropClarity"] = Double(share)
            scene.backdropScale = 1
        }
        if tabBar { (scene.renderOptions.pyramidEdgeMode, scene.renderOptions.pyramidReach) = (1, 0) }
        if let innerMin, look.outlineBlur == nil { scene.tuneGroup(innerMinimum: innerMin) }
        if look.contentLensing { scene.foreground = look.lensDepth.map { .contentDisplacement(depth: Double($0)) } ?? .contentLensing }
        if clipPath {
            for name in ["ShadowOpacity", "RingShadowOpacity"] where scene.inputs.numbers[name] != nil { scene.inputs.numbers[name] = 0 }
        }
        guard let core = MetalGlassPlan(scene: scene, pad: 8) else { return nil }
        guard grouped else { return (core, nil) }
        let reach = max(smoothness, 3 * Double(look.outlineBlur ?? 0))
        let cast = look.elevation == nil ? 0 : core.root.shadowReach
        let group = MetalGlassGroupLayout(boxes: frames.map(\.frame), spacing: max(reach, cast), dark: look.dark)
        guard group.rect[2] * scene.scale <= groupLimit, group.rect[3] * scene.scale <= groupLimit else { return (core, nil) }
        return (core, group)
    }

    public static func singleField(_ rect: CGRect, scale: CGFloat) -> Bool {
        let w = rect.width * scale, h = rect.height * scale
        return w > 2 && h > 2 && w <= 4096 && h <= 4096
    }
}

extension MetalGlassPlan {
    public func lens(frame: CGRect, bounds: CGRect) -> (rect: CGRect, local: CGPoint, frame: CGRect) {
        let rect = CGRect(glassBox: contentRect(glass: frame.glassBox))
        let shifted = localRect(frame)
        let sx = bounds.width / max(frame.width, 1), sy = bounds.height / max(frame.height, 1)
        let local = CGPoint(x: bounds.minX + (rect.minX - shifted.minX) * sx, y: bounds.minY + (rect.minY - shifted.minY) * sy)
        return (rect, local, shifted)
    }

    public func localRect(_ rect: CGRect) -> CGRect {
        rect.offsetBy(dx: -CGFloat(canvas[0]), dy: -CGFloat(canvas[1]))
    }

    public func localRect(_ box: [Double]) -> CGRect { localRect(CGRect(glassBox: box)) }

    public func roundedMember(_ element: MetalGlassElement) -> MetalGlassElement {
        var local = element
        local.frame[0] -= canvas[0]
        local.frame[1] -= canvas[1]
        local.gradientOvalization = root.elements[0].gradientOvalization
        return local
    }
}

extension MetalGlassScene {
    public mutating func flatten(_ share: Double) {
        let black = 0.105
        var targets = [("FaceColorMatrixBlack", black), ("FaceColorMatrixWhite", black + 0.18), ("FaceColorMatrixSaturation", 1.0)]
        targets += ["BlurOpacity0", "BlurOpacity1", "BlurFillNormalOpacity", "BlurFillDarkenOpacity", "BleedOpacity", "RefractionOpacity", "InnerRefractionAmount"].map { ($0, 0.0) }
        for (name, target) in targets { inputs[name] += (target - inputs.num(name)) * share }
        rim?.keyAmount *= 1 - 0.55 * share
        rim?.fillAmount *= 1 - 0.55 * share
    }
}
