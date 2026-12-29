import CLoomHost
import Foundation
import LoomCore

enum GlassClock {
    static var override: (() -> Double)?
    static var frameTime = 0.0
    private static var stamp = LoomHostClock.now

    static func frame(_ time: Double) {
        frameTime = time
        stamp = LoomHostClock.now
    }

    static func now() -> Double {
        if let override { return override() }
        if GlassHost.capturing { return frameTime }
        return frameTime + LoomHostClock.now - stamp
    }
}

struct GlassLabel {
    var x = 0
    var y = 0
    var width = 0
    var height = 0
    var advance = 0.0
    var coverage: [UInt8] = []
}

final class GlassLabels {
    var rasterize: (String, Double, CGPoint, Bool) -> GlassLabel = { text, scale, at, light in
        let made = loom_label_mask(text, Palette.system, Float(MetalGlassSegmentedLayout.fontSize), 400, 0, Float(scale), Float(at.x), Float(at.y), light)
        var label = GlassLabel(x: Int(made.x), y: Int(made.y), width: Int(made.width), height: Int(made.height), advance: Double(made.advance))
        let count = label.width * label.height
        if count > 0 {
            var pixels = [UInt8](repeating: 0, count: count)
            if loom_label_mask_copy(&pixels, count) { label.coverage = pixels }
        }
        return label
    }
    private var cache: [String: GlassLabel] = [:]

    private func label(_ text: String, scale: Double, at: CGPoint, light: Bool) -> GlassLabel {
        let fx = Double(at.x) * scale, fy = Double(at.y) * scale
        let wholeX = fx.rounded(.down), wholeY = fy.rounded(.down)
        let key = "\(light)|\(scale)|\(Int((fx - wholeX) * 16))|\(Int((fy - wholeY) * 16))|\(text)"
        var made: GlassLabel
        if let kept = cache[key] {
            made = kept
        } else {
            made = rasterize(text, scale, at, light)
            made.x -= Int(wholeX)
            made.y -= Int(wholeY)
            if cache.count > 256 { cache.removeAll() }
            cache[key] = made
        }
        made.x += Int(wholeX)
        made.y += Int(wholeY)
        return made
    }

    func advance(_ text: String, scale: Double) -> Double { label(text, scale: scale, at: .zero, light: false).advance }

    func mask(_ text: String, scale: Double, at: CGPoint, light: Bool) -> GlassProgramMask? {
        let made = label(text, scale: scale, at: at, light: light)
        guard made.width > 0, made.coverage.count == made.width * made.height else { return nil }
        return GlassProgramMask(coverage: made.coverage, width: made.width, height: made.height,
                                rect: CGRect(x: Double(made.x) / scale, y: Double(made.y) / scale, width: Double(made.width) / scale, height: Double(made.height) / scale))
    }
}

final class SegmentedGlass: GlassSegmentedInput {
    public weak var element: Element?

    init(_ element: Element, layout: MetalGlassSegmentedLayout, selected: Int?) {
        self.element = element
        super.init(layout: layout, selected: selected)
    }

    override func receiptTime() -> Double { GlassClock.now() }
}

final class PressGlass {
    public weak var element: Element?
    var press: MetalGlassPress

    init(_ element: Element, at local: CGPoint, press: MetalGlassPress? = nil) {
        self.element = element
        self.press = press ?? LoomGlassTouchPlan.glow(size: element.layerFrame.size)
        self.press.press(at: local, time: GlassClock.now())
    }

    func state(at t: Double) -> (state: MetalGlassPress.State, moving: Bool) {
        let now = press.state(at: t)
        let moving = [0.02, 0.05, 0.11].contains { offset in
            let later = press.state(at: t + offset)
            return abs(later.scale - now.scale) > 1e-4 || abs(later.glowOpacity - now.glowOpacity) > 1e-3 || abs(later.bigGlowOpacity - now.bigGlowOpacity) > 1e-3
                || abs(later.glowSize - now.glowSize) > 0.05 || hypot(later.glowCenter.x - now.glowCenter.x, later.glowCenter.y - now.glowCenter.y) > 0.05
        }
        return (now, moving)
    }
}

struct ThumbLens {
    typealias Look = (frame: CGRect, size: CGSize, optics: Double, lift: Double, moves: Bool)
    private var glass: LoomGlassLensSprings?
    private var goal: LoomThumbLensPose?
    private var opacity = Track(1.0)

    var isInstalled: Bool { glass != nil }

    mutating func aim(_ pose: LoomThumbLensPose, _ fade: LoomCurve?, animated: Bool, at time: Double) {
        if glass == nil {
            guard pose.isLifted else { return }
            glass = LoomGlassLensSprings()
            glass?.place(pose.start, progress: 0)
        }
        if goal?.frame != pose.frame || goal?.isLifted != pose.isLifted {
            goal = pose
            if animated { glass?.move(to: pose.frame, progress: Double(pose.progress), receipt: time) }
            else { glass?.place(pose.frame, progress: Double(pose.progress)) }
        }
        _ = opacity.aim(Double(pose.thumbOpacity(covered: true)), fade, at: time)
    }

    mutating func look(at time: Double) -> (glass: Look, thumb: Double, moves: Bool)? {
        guard let look = glass?.presentation(at: time) else { return nil }
        let moves = look.moves || opacity.moves(at: time)
        guard moves || look.optics > 0.001 else {
            self = ThumbLens()
            return nil
        }
        return (look, opacity.value(at: time), moves)
    }
}

extension GlassRenderer {
    func lens(_ element: Element, rect: CGRect, zoom: Double, progress: Double, dark: Bool) -> Bool {
        let key = GlassKey(numbers: [zoom, Double(rect.minX), Double(rect.minY), Double(rect.width), Double(rect.height), progress, dark ? 1 : 0], text: [])
        return draw(GlassCacheID(element: ObjectIdentifier(element), part: 2), key) {
            let canvas = Self.canvas(zoom), scale = GlassHost.scale * zoom
            guard let plan = GlassProgramBuilder.lensPlan(rect: rect, canvas: canvas, scale: scale) else { return rect.intersects(Self.visible(zoom)) ? nil : [] }
            return Self.program(plan) { $0.lens(rect: rect, canvas: canvas, scale: scale, progress: progress, dark: dark, plan: plan) }
        }
    }

    func segmented(_ element: Element, _ frame: GlassProgramSegmented, zoom: Double, labels: GlassLabels) -> Bool {
        let picture = frame.picture
        return draw(GlassCacheID(element: ObjectIdentifier(element), part: 3), GlassKey(numbers: [zoom] + picture.numbers, text: picture.text)) {
            let scale = GlassHost.scale
            guard let (plan, _) = frame.plan(canvas: Self.canvas(zoom), scale: scale, zoom: zoom, gamma: Self.gamma) else {
                return CGRect(origin: frame.origin, size: frame.layout.controlSize).intersects(Self.visible(zoom)) ? nil : []
            }
            let masks = frame.layout.labels.indices.map { i -> GlassProgramMask? in
                let at = GlassProgramSegmented.labelBaseline(frame.layout, index: i)
                return labels.mask(frame.layout.labels[i], scale: scale, at: CGPoint(x: at.x + frame.origin.x, y: at.y + frame.origin.y), light: frame.dark)
            }
            return Self.program(plan) { $0.segmented(frame, plan: plan, labels: masks) }
        }
    }
}
