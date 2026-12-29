import CLoomBridge
import CLoomHost
import Foundation
import LoomCore

final class GlassWave {
    private static let shade = 0.07
    private static let steps = [-1.593, -0.967, -0.589, -0.282, 0, 0.282, 0.589, 0.967, 1.593]

    private(set) var spec: LoomGlassWaveSpec
    private var shapes = LoomGlassWaveShapes()
    private var active = false
    private var still = false
    private var drawn: Double?
    private(set) var colors = LoomGlassWaveColors<Ink, Ink>()

    init(_ spec: LoomGlassWaveSpec, seeded: Bool = GlassHost.capturing) {
        self.spec = spec
        _ = shapes.configure(Self.seeded(spec, seeded), after: LoomGlassWaveSpec())
    }

    private static func seeded(_ spec: LoomGlassWaveSpec, _ capturing: Bool) -> LoomGlassWaveSpec {
        var spec = spec
        if spec.seed == nil, capturing { spec.seed = 1 }
        return spec
    }

    static func of(_ e: Element, capturing: Bool = GlassHost.capturing) -> GlassWave {
        let spec = LoomGlassWaveSpec(e.style.glassWave)
        if let known = e.renderObject as? GlassWave {
            let previous = known.spec
            known.spec = spec
            _ = known.shapes.configure(seeded(spec, capturing), after: seeded(previous, capturing))
            return known
        }
        let made = GlassWave(spec, seeded: capturing)
        e.renderObject = made
        return made
    }

    private var flows: Bool {
        LoomGlassWaveRuntimePlan.shouldAnimateWave(isFlat: spec.flat, reducesMotion: still, discSettled: spec.disc == nil ? nil : shapes.disc?.settled, specAnimated: spec.animated, appActive: active)
    }
    var isMoving: Bool { flows || colors.isFading }

    func update(_ level: Double, _ ends: [Ink], active: Bool, still: Bool, at time: Double) {
        self.active = active
        self.still = still
        if shapes.hears(level) { shapes.setLevel(level, of: spec) }
        if let drawn, time > drawn {
            let seconds = LoomGlassWaveRuntimePlan.step(time - drawn)
            if flows { shapes.advance(by: seconds) }
            colors.advance(by: seconds)
        }
        drawn = time
        colors.change(to: ends, fades: !still)
        colors.show(ends) { $0.mixed($1, $2) }
    }

    static func crest(_ values: [Float], _ index: Int, in bounds: CGRect, spec: LoomGlassWaveSpec) -> (arcs: [LoomGlassWaveArc], ink: LoomGlassWaveInk)? {
        let area = LoomGlassWaveArea(width: Double(bounds.width), center_x: Double(bounds.midX), center_y: Double(bounds.midY),
                                     rest: Double(spec.rest), amplitude: Double(spec.amplitude), disc: spec.disc != nil)
        let count = area.disc ? LoomGlassDiscModel.pointCount : LoomGlassWaveModel.pointCount - 1
        var arcs = [LoomGlassWaveArc](repeating: LoomGlassWaveArc(), count: count)
        let ink = loom_glass_wave_crest(values, values.count, index, area, &arcs, count)
        return ink.opacity > 0 ? (arcs, ink) : nil
    }

    func paint(_ c: Canvas, _ bounds: CGRect) {
        if c.alpha < 1, c.faded({ self.paint($0, bounds); return true }) { return }
        let ends = colors.shown
        let angle = atan2(c.t.b, c.t.a) * 180 / .pi + 90
        func fill(_ ink: LoomGlassWaveInk) {
            let from = ink.low.isFinite ? ink.low : 0, to = ink.high.isFinite ? ink.high : Double(bounds.width)
            let span = max(0.001, to - from), alpha = ink.opacity * c.alpha
            loom_gradient(Float(angle))
            loom_gradient_stop(Float(-from / span), ends[0].opaque(alpha).packed)
            loom_gradient_stop(Float((Double(bounds.width) * 2 - from) / span), ends[1].opaque(alpha).packed)
            loom_path_fill(0, false)
        }
        if spec.disc == nil, spec.flat {
            let bar = CGRect(x: 0, y: 0, width: bounds.width, height: min(spec.rest, bounds.height))
            return c.fill(bar, Radii(Double(spec.rest) / 2).clamped(bar.size), nil, gradient: Gradient(stops: [(0, ends[0].opaque(1)), (1, ends[0].mixed(ends[1], 0.5).opaque(1))], angle: angle))
        }
        c.clipping(bounds, Radii()) { c in
            guard let values = shapes.parameters(width: bounds.width, spec: spec) else { return }
            let first = spec.flat ? 2 : 3 - spec.crests
            let edge = Double(spec.edgeInset(width: bounds.width) * bounds.width)
            for index in first..<3 {
                guard let (arcs, ink) = Self.crest(values, index, in: bounds, spec: spec) else { return }
                if spec.disc != nil {
                    loom_path_begin()
                    c.move(arcs[0].start.0, arcs[0].start.1)
                    for arc in arcs {
                        c.cubic(arc.out.0, arc.out.1, arc.into.0, arc.into.1, arc.end.0, arc.end.1)
                    }
                    loom_path_close()
                } else {
                    if index == first { shadow(c, Double(bounds.width), edge, arcs) }
                    outline(c, Double(bounds.width), edge, arcs)
                }
                fill(ink)
            }
        }
    }

    private func edge(_ c: Canvas, _ arcs: [LoomGlassWaveArc], lowered dy: Double = 0) {
        for arc in arcs.reversed() {
            c.cubic(arc.into.0, arc.into.1 + dy, arc.out.0, arc.out.1 + dy, arc.start.0, arc.start.1 + dy)
        }
    }

    private func outline(_ c: Canvas, _ width: Double, _ x: Double, _ arcs: [LoomGlassWaveArc]) {
        let rest = Double(spec.rest), y = min(rest, width) / 2, k = 0.4477152501
        loom_path_begin()
        c.move(x, 0)
        c.line(width - x, 0)
        c.cubic(width - x * k, 0, width, y * k, width, y)
        c.line(width, rest - y)
        c.cubic(width, rest - y * k, width - x * k, rest, width - x, rest)
        edge(c, arcs)
        c.cubic(x * k, rest, 0, rest - y * k, 0, rest - y)
        c.line(0, y)
        c.cubic(0, y * k, x * k, 0, x, 0)
        loom_path_close()
    }

    private func shadow(_ c: Canvas, _ width: Double, _ x: Double, _ arcs: [LoomGlassWaveArc]) {
        let rest = Double(spec.rest)
        for (i, step) in Self.steps.enumerated() {
            let dy = LoomGlassWaveSpec.shadowDrop + step * LoomGlassWaveSpec.shadowBlur, side = rest + max(0, dy)
            let left = x * (1 - (Double(i) + 0.5) / Double(Self.steps.count) / 2)
            loom_path_begin()
            c.move(width - x, rest)
            c.line(width - left, rest)
            c.line(width - left, side)
            c.line(width - x, side)
            c.line(width - x, rest + dy)
            edge(c, arcs, lowered: dy)
            c.line(x, side)
            c.line(left, side)
            c.line(left, rest)
            c.line(x, rest)
            loom_path_close()
            loom_path_fill(Ink(0, 0, 0, Self.shade / Double(Self.steps.count) * c.alpha).packed, false)
        }
    }
}

extension Painter {
    func glassWave(_ e: Element, _ c: Canvas, _ bounds: CGRect) -> Bool {
        guard bounds.width > 0, bounds.height > 0 else { return false }
        let capturing = GlassHost.capturing || clock.usesRecordedTime
        let wave = GlassWave.of(e, capturing: capturing)
        let ends = (0..<2).map { i in
            let value = wave.spec.color(at: i)
            return palette.ink(value == .null ? e.effectiveForeground : ColorRef(value), "accent")
        }
        wave.update(e.style.value, ends, active: capturing || RenderWindows.isActive, still: reducesMotion, at: time)
        wave.paint(c, bounds)
        return wave.isMoving
    }
}
