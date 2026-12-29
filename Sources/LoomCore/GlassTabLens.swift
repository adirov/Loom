import CLoomBridge
import Foundation

public struct GlassTabLens {
    public static let lift = loom_tab_lift()
    public let rect: CGRect
    public let size: CGSize
    private let appearance: LoomTabAppearance

    public init(rect: CGRect, size: CGSize, optics: Double, progress: Double) {
        self.rect = rect
        self.size = size
        appearance = loom_tab_appearance(Double(size.height), optics, progress)
    }

    public var optics: Double { appearance.optics }
    public var progress: Double { appearance.progress }
    public var fullHeight: Double { appearance.height }
    public var iconOpacity: Double { appearance.opacity }
    public var magnification: Double { appearance.magnification }
    public var innerShadow: (drop: Double, blur: Double, opacity: Double) { (appearance.drop, appearance.blur, appearance.shadow) }

    public static func wholePixels(_ rect: CGRect, scale: Double) -> [Int] {
        let p = loom_tab_pixels(.init(rect), scale)
        return [p.x, p.y, p.width, p.height]
    }

    public func missedEdges(scale: Double, origin: [Int], size: [Int]) -> [[Int]] {
        guard origin.count >= 2, size.count >= 2 else { return [] }
        let bounds = LoomTabPixels(x: origin[0], y: origin[1], width: size[0], height: size[1])
        var edges = [LoomTabPixels](repeating: .init(), count: 4)
        let count = loom_tab_edges(.init(rect), scale, bounds, &edges, 4)
        return edges.prefix(count).map { [$0.x, $0.y, $0.width, $0.height] }
    }

    private func mix(_ from: Double, _ to: Double) -> Double { from + (to - from) * optics }

    private func shape(canvas: [Double], scale: Double) -> MetalGlassScene? {
        guard size.width > 0, size.height > 0,
              var s = MetalGlassControlScenes.lens(frame: CGRect(origin: rect.origin, size: size), canvas: canvas, scale: scale) else { return nil }
        s.shapeTransform = [Double(rect.minX), Double(rect.minY), Double(rect.width / size.width), Double(rect.height / size.height)]
        s.renderOptions.pyramidCoversStretch = true
        return s
    }

    public func scene(canvas: [Double], scale: Double) -> MetalGlassScene? {
        guard var s = shape(canvas: canvas, scale: scale) else { return nil }
        let h = fullHeight, r = h / 2
        s.inputs.numbers[.innerRefractionAmount] = -0.15 * h
        s.inputs.numbers[.innerRefractionHeight] = 0.10 * h
        s.inputs.numbers[.shadowAmount] = 0.25 * h
        s.inputs.numbers[.keyFillHighlightEffectOffset] = -2 / max(2, scale)
        for (name, start) in Self.resting { s.inputs.numbers[name] = mix(start, s.inputs.numbers[name] ?? start) }
        if var fill = s.inputs.colors["ShadowColorMatrixFillColor"], fill.count == 4 {
            fill[3] *= optics
            s.inputs.colors["ShadowColorMatrixFillColor"] = fill
        }
        s.inputs.shadowOffset = [0, mix(8, 7)]
        if var rim = s.rim {
            rim.diffuseAmountScale *= optics
            rim.diffuseHeightScale *= optics
            rim.diffuseSpreadScale *= optics
            rim.keyColor[3] *= optics
            rim.fillColor[3] *= optics
            rim.opacity *= optics
            s.rim = rim
        }
        if var f = s.foreground {
            f.refractionHeight = max(1e-3, mix(16, 0))
            f.refractionOffset = mix(-3.3, 0)
            f.aberrationAmount = mix(0, h / 19)
            f.aberrationHeight = max(1e-3, mix(6.6, 0))
            f.aberrationOffset = mix(0, r / 0.9)
            f.aberrationAngle = mix(.pi / 2, f.aberrationAngle)
            f.edgeStart = mix(0, -0.4 * r)
            f.edgeOpacityEnd = mix(1, 0)
            s.foreground = f
        }
        return s
    }

    private static let resting: KeyValuePairs<MetalGlassNumber, Double> = [
        .bleedDistance0: 0, .blurDistance0: 0, .faceOpacity: 0, .innerRefractionAmount: 0, .innerRefractionHeight: 0, .keyFillHighlightAmount: 0.4,
        .keyFillHighlightEffectOffset: 0, .keyFillHighlightHeight: 0, .keyFillHighlightSpread: 5 * .pi / 12, .keyFillHighlightSpreadSDR: 5 * .pi / 12,
        .maxHeadroom: 1.2, .refractionDistance0: 0, .ringShadowBlurRadius: 1, .ringShadowMask: 1, .ringShadowOffset: 0, .ringShadowOpacity: 0,
        .ringShadowStrokeWidth: 0, .shadowAmount: 0, .shadowRadius: 0]

    private func displacement(_ amount: Double, height: Double, ovalization: Double, canvas: [Double], scale: Double) -> GlassSegmentedPasses.Displacement? {
        guard height > 0, var s = shape(canvas: canvas, scale: scale) else { return nil }
        s.elements[0].gradientOvalization = ovalization
        return GlassSegmentedPasses.Displacement(scene: s, lens: rect, height: height, amount: Float(amount * scale), flex: 1)
    }

    public func backdrop(canvas: [Double], scale: Double) -> GlassSegmentedPasses.Displacement? {
        guard progress > 0, var step = displacement(9 * progress, height: fullHeight * 36 / 70, ovalization: 0.5, canvas: canvas, scale: scale) else { return nil }
        step.inside = true
        return step
    }

    public func icons(canvas: [Double], scale: Double) -> [GlassSegmentedPasses.Displacement] {
        guard optics > 0 else { return [] }
        let r = fullHeight / 2
        return [displacement(-17.5 * optics, height: 11.2, ovalization: 0.5, canvas: canvas, scale: scale),
                displacement(-0.4 * r * optics, height: 0.32 * r * optics, ovalization: 0, canvas: canvas, scale: scale)].compactMap { $0 }
    }
}
