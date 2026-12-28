import Foundation
import LoomCore
import LoomCoreAnimation
import LoomGeometry

protocol Blended: Equatable {
    func blended(_ to: Self, _ t: Double) -> Self
}

extension Double: Blended {
    func blended(_ to: Double, _ t: Double) -> Double { self + (to - self) * t }
}

extension CGPoint: Blended {
    func blended(_ to: CGPoint, _ t: Double) -> CGPoint { CGPoint(x: Double(x).blended(Double(to.x), t), y: Double(y).blended(Double(to.y), t)) }
}

extension CGSize: Blended {
    func blended(_ to: CGSize, _ t: Double) -> CGSize {
        CGSize(width: max(0, Double(width).blended(Double(to.width), t)), height: max(0, Double(height).blended(Double(to.height), t)))
    }
}

extension Array: Blended where Element: Blended {
    func blended(_ to: [Element], _ t: Double) -> [Element] { zip(self, to).map { $0.blended($1, t) } }
}

extension Insets: Blended {
    func blended(_ to: Insets, _ t: Double) -> Insets {
        func side(_ from: CGFloat, _ to: CGFloat) -> CGFloat { max(0, CGFloat(Double(from).blended(Double(to), t))) }
        return Insets(top: side(top, to.top), leading: side(leading, to.leading), bottom: side(bottom, to.bottom), trailing: side(trailing, to.trailing))
    }
}

extension Radii: Blended {
    func blended(_ to: Radii, _ t: Double) -> Radii {
        var out = Radii()
        out.tl = max(0, tl.blended(to.tl, t))
        out.tr = max(0, tr.blended(to.tr, t))
        out.br = max(0, br.blended(to.br, t))
        out.bl = max(0, bl.blended(to.bl, t))
        return out
    }
}

extension StrokeTrim: Blended {
    func blended(_ to: StrokeTrim, _ t: Double) -> StrokeTrim { StrokeTrim(start: start.blended(to.start, t), end: end.blended(to.end, t)) }
}

extension LoomRotation3D: Blended {
    func blended(_ to: LoomRotation3D, _ t: Double) -> LoomRotation3D {
        var out = to
        for axis in 0..<3 {
            out.degrees[axis] = to.degrees[axis] - (to.degrees[axis] - degrees[axis]).remainder(dividingBy: 360) * (1 - t)
        }
        out.depth = (isZero ? to.depth : depth).blended(to.isZero ? depth : to.depth, t)
        return out
    }
}

struct Turn: Blended {
    var sx = 1.0, sy = 1.0, angle = 0.0, x = 0.0, y = 0.0
    var spin = LoomRotation3D()
    var matrix: LoomTransform3D?
    let anchor: CGPoint

    init(_ e: Element) {
        let s = e.style
        sx = Double(s.scale * s.scaleX) * (s.flipsForRightToLeft ? -1 : 1)
        sy = Double(s.scale * s.scaleY)
        angle = Double(s.rotation)
        x = Double(s.offsetX)
        y = Double(s.offsetY)
        if !s.rotation3D.isNull, let rotation = LoomRotation3D(s.rotation3D) { spin = rotation }
        if !s.transform.isNull { matrix = LoomTransform3D(e) }
        anchor = s.transformAnchor
    }

    init(_ card: LoomChildSwap.Card) {
        (sx, sy) = (card.scale, card.scale)
        (spin.degrees.y, spin.depth) = (card.degrees, -1 / LoomChildSwap.perspective)
        anchor = CGPoint(x: 0.5, y: 0.5)
    }

    func blended(_ to: Turn, _ t: Double) -> Turn {
        var out = to
        out.sx = sx.blended(to.sx, t)
        out.sy = sy.blended(to.sy, t)
        out.angle = angle + (to.angle - angle).remainder(dividingBy: 360) * t
        out.x = x.blended(to.x, t)
        out.y = y.blended(to.y, t)
        if spin != to.spin { out.spin = spin.blended(to.spin, t) }
        if matrix != nil || to.matrix != nil { out.matrix = (matrix ?? .identity).interpolated(to: to.matrix ?? .identity, by: CGFloat(t)) }
        return out
    }

    var facesAway: Bool { matrix?.turned(by: spin).facesAway ?? (!spin.isZero && spin.transform.facesAway) }

    func pose(_ frame: CGRect) -> Affine {
        let place = Affine.translation(Double(frame.minX), Double(frame.minY))
        guard matrix != nil || sx != 1 || sy != 1 || angle != 0 || x != 0 || y != 0 || !spin.isZero else { return place }
        let w = Double(frame.width * anchor.x), h = Double(frame.height * anchor.y)
        var pose = Affine.translation(-w, -h)
        if let matrix {
            pose = pose.then(matrix.flat(spin, size: frame.size, anchor: anchor))
        } else if !spin.isZero {
            pose = pose.then(Affine(flat: spin.transform.flattened(around: CGPoint(x: frame.width * (0.5 - anchor.x), y: frame.height * (0.5 - anchor.y)))))
        }
        return pose.then(.rotation(angle * .pi / 180)).then(.scale(sx, sy)).then(.translation(w + x, h + y)).then(place)
    }

    var isDeep: Bool { matrix != nil || !spin.isZero }

    func whole(_ frame: CGRect) -> Homography? {
        guard isDeep, let tilted = Homography(tilted: matrix?.turned(by: spin) ?? spin.transform) else { return nil }
        let w = Double(frame.width * anchor.x), h = Double(frame.height * anchor.y)
        let rest = Affine.rotation(angle * .pi / 180).then(.scale(sx, sy)).then(.translation(w + x + Double(frame.minX), h + y + Double(frame.minY)))
        return Homography(.translation(-w, -h)).then(tilted).then(Homography(rest))
    }
}

struct Tone: Blended {
    var color: ColorRef?
    var ink: Ink?
    var state = false

    static func == (a: Tone, b: Tone) -> Bool { a.color == b.color }

    func blended(_ to: Tone, _ t: Double) -> Tone {
        let from = ink ?? to.ink?.opaque(0), end = to.ink ?? ink?.opaque(0)
        guard var from, var end else { return to }
        if from.a == 0 { from = end.opaque(0) }
        if end.a == 0 { end = from.opaque(0) }
        return Tone(color: to.color, ink: from.mixed(end, max(0, min(1, t))), state: to.state)
    }
}

private extension CGPoint {
    static func + (a: CGPoint, b: CGPoint) -> CGPoint { CGPoint(x: a.x + b.x, y: a.y + b.y) }
    static func - (a: CGPoint, b: CGPoint) -> CGPoint { CGPoint(x: a.x - b.x, y: a.y - b.y) }
    func isNear(_ p: CGPoint) -> Bool { abs(x - p.x) < 0.01 && abs(y - p.y) < 0.01 }
}

final class Pace {
    let curve: LoomCurve
    let start: Double
    private let played: LoomCurve
    private var latest: (time: Double, progress: Double)?

    init(_ curve: LoomCurve, from start: Double) {
        (self.curve, self.start) = (curve, start)
        var played = curve
        let playing = curve.playingDuration
        played.duration = playing < Double(Float.greatestFiniteMagnitude) ? playing : curve.duration
        self.played = played
    }

    func isOver(at time: Double, after tail: Double = 0) -> Bool { time - start >= played.delay + played.duration + tail }

    func progress(at time: Double) -> Double {
        if let latest, latest.time == time { return latest.progress }
        let progress = played.progress(at: time - start)
        latest = (time, progress)
        return progress
    }
}

struct Track<Value: Blended> {
    private(set) var target: Value
    private var start: (value: Value, pace: Pace)?

    init(_ value: Value) { target = value }

    func value(at time: Double) -> Value {
        guard let start else { return target }
        return start.value.blended(target, start.pace.progress(at: time))
    }

    mutating func aim(_ value: Value, _ curve: LoomCurve?, at time: Double, keeps: Bool = false, tail: Double = 0) -> Value {
        aim(value, pace: curve.map { Pace($0, from: time) }, at: time, keeps: keeps, tail: tail)
    }

    mutating func aim(_ value: Value, pace: @autoclosure () -> Pace?, at time: Double, keeps: Bool = false, tail: Double = 0) -> Value {
        if let start, start.pace.isOver(at: time, after: tail) { self.start = nil }
        if value != target { start = run(pace(), at: time, keeps: keeps) }
        target = value
        return self.value(at: time)
    }

    fileprivate func run(_ pace: Pace?, at time: Double, keeps: Bool) -> (value: Value, pace: Pace)? {
        pace.map { (value: value(at: time), pace: $0) } ?? (keeps ? start : nil)
    }

    var running: Bool { start != nil }

    func moves(at time: Double) -> Bool { start.map { !$0.pace.isOver(at: time) } ?? false }
}

extension Track where Value == CGPoint {
    mutating func carry(to point: CGPoint) {
        if let start {
            let value = CGPoint(x: start.value.x + point.x - target.x, y: start.value.y + point.y - target.y)
            self.start = (value, start.pace)
        }
        target = point
    }
}

final class PathMaskFrame {
    let path: PathFrame?
    let width: Double?
    let trim: StrokeTrim

    init(path: PathFrame?, width: Double?, trim: StrokeTrim) {
        self.path = path
        self.width = width
        self.trim = trim
    }
}

struct Shown {
    var frame: CGRect
    var opacity: Double
    var turn: Turn
    var radii: Radii
    var fill: Tone
    var border: Double
    var edge: Tone
    var sides: [CGRect]?
    var shadow: LoomShadowPlan?
    var dividerInk: Ink?
    var gradientColors: [Ink]?
    var gradientStops: [Double]?
    var gradientAngle: Double?
    var blur: Double?
    var shadowOpacity: Double?
    var revealMask: LoomKeyframeMask?
    var rectMask: LoomKeyframeMask?
    var reveal: TextReveal?
    var pathFrame: PathFrame?
    var pathStroke: StrokeTrim?
    var dashPhase: Double?
    var strokeWidth: Double?
    var letters: LoomShownLetters?
    var pathMask: PathMaskFrame?

    var maskSpace: CGRect { CGRect(origin: .zero, size: frame.size) }
}

final class KeptLook {
    let shown: Shown

    init(_ shown: Shown) { self.shown = shown }
}

final class LaidLook {
    let rest: Animations.Rest
    let lead: CGPoint
    private let shown: Shown

    init(_ rest: Animations.Rest, _ lead: CGPoint, _ shown: Shown) { (self.rest, self.lead, self.shown) = (rest, lead, shown) }

    func moving(below lead: CGPoint) -> Moving { Moving(KeptLook(shown), shown.frame.offsetBy(dx: self.lead.x - lead.x, dy: self.lead.y - lead.y)) }
}

@dynamicMemberLookup
final class Moving {
    let frame: CGRect
    private let look: KeptLook

    init(_ look: KeptLook, _ frame: CGRect) { (self.look, self.frame) = (look, frame) }

    convenience init(_ shown: Shown) { self.init(KeptLook(shown), shown.frame) }

    var shown: Shown {
        var out = look.shown
        out.frame = frame
        return out
    }

    @inline(__always) subscript<Value>(dynamicMember path: KeyPath<Shown, Value>) -> Value { look.shown[keyPath: path] }
}

private struct KeyframeFill {
    let colors: [ColorRef?]
    let segments: LoomKeyframeSegments

    init?(_ frames: LoomKeyframes, for element: Element) {
        let shape = element.kind == .rect || element.kind == .circle || element.kind == .divider || !element.style.pathData.isEmpty
        let name = shape && frames.colors["foreground"] != nil ? "foreground" : "background"
        guard let values = frames.colors[name], values.count >= 2 else { return nil }
        colors = values.map { ColorRef($0) }
        segments = LoomKeyframeSegments(count: values.count, in: frames, named: name)
    }

    func ink(at progress: Double, palette: Palette) -> Ink? {
        guard let part = segments.sample(at: progress), part.fraction.isFinite else { return nil }
        func resolve(_ i: Int) -> Ink {
            colors[i].map { palette.ink($0, "text") } ?? Ink(0, 0, 0, 0)
        }
        if part.fraction <= 0 { return resolve(part.from) }
        if part.fraction >= 1 { return resolve(part.to) }
        return resolve(part.from).mixedPremultiplied(resolve(part.to), part.fraction)
    }
}

private struct GradientTrack<Item> {
    let frames: [[Item]]
    let segments: LoomKeyframeSegments

    init?(_ k: LoomKeyframes, name: String, decode: ([Value]) -> [Item]) {
        guard let source = k.lists[name], source.count >= 2 else { return nil }
        let rows = source.map { decode($0.asList ?? []) }
        guard let first = rows.first, !first.isEmpty, rows.allSatisfy({ $0.count == first.count }) else { return nil }
        frames = rows
        segments = LoomKeyframeSegments(count: rows.count, in: k, named: name)
    }

    func sample<Output>(_ progress: Double, count: Int, mix: (Item, Item, Double) -> Output) -> [Output]? {
        guard frames[0].count == count, let part = segments.sample(at: progress), part.fraction.isFinite else { return nil }
        let t = min(1, max(0, part.fraction))
        return zip(frames[part.from], frames[part.to]).map { mix($0.0, $0.1, t) }
    }
}

struct PathFrame: Blended {
    let content: VectorContent
    let node: VectorNode

    init?(_ data: String) {
        guard let content = Images.compilePath(data)?.content,
              let node = content.nodes.first(where: { !$0.group && $0.verbCount > 0 }) else { return nil }
        self.content = content
        self.node = node
    }

    private init(content: VectorContent, node: VectorNode) {
        self.content = content
        self.node = node
    }

    static func fit(_ box: CGRect, in size: CGSize) -> Affine {
        let t = LoomPathPlacement.fit(box, in: size)
        return Affine(a: Double(t.a), b: Double(t.b), c: Double(t.c), d: Double(t.d), tx: Double(t.tx), ty: Double(t.ty))
    }

    fileprivate func refitted(from old: PathFrame, to new: PathFrame, in size: CGSize) -> PathFrame {
        guard let from = old.content.box(old.node), let to = new.content.box(new.node), from != to,
              let back = Self.fit(to, in: size).inverse else { return self }
        let move = Self.fit(from, in: size).then(back)
        var result = content
        for i in stride(from: 0, to: result.points.count - 1, by: 2) {
            let point = move.apply(Double(result.points[i]), Double(result.points[i + 1]))
            result.points[i] = Float(point.x)
            result.points[i + 1] = Float(point.y)
        }
        return PathFrame(content: result, node: node)
    }

    func blended(_ to: PathFrame, _ t: Double) -> PathFrame {
        if t == 0 { return self }
        if t == 1 { return to }
        var result = content
        result.points = zip(content.points, to.content.points).map { a, b in
            Float(Double(a) + (Double(b) - Double(a)) * t)
        }
        return PathFrame(content: result, node: node)
    }
}

private struct MorphingPath {
    private var data: String
    private var track: Track<PathFrame>?

    init(_ data: String) { self.data = data }

    var running: Bool { track != nil }

    func value(at time: Double) -> PathFrame? { track?.value(at: time) }

    mutating func aim(_ next: String, fits: Bool, in size: CGSize, _ curve: LoomCurve?, at time: Double, keeps: Bool, tail: Double) -> PathFrame? {
        if next != data {
            let old = track ?? PathFrame(data).map(Track.init)
            track = nil
            data = next
            if let old, let run = old.run(curve.map { Pace($0, from: time) }, at: time, keeps: keeps), let new = PathFrame(next),
               let start = LoomPathMorph.start(from: fits ? run.value.refitted(from: old.target, to: new, in: size) : run.value, to: new, commands: \.content.verbs) {
                var morph = Track(start)
                _ = morph.aim(new, pace: run.pace, at: run.pace.start)
                track = morph
            }
        }
        guard let target = track?.target, let shown = track?.aim(target, curve, at: time, tail: tail), track?.running == true else {
            track = nil
            return nil
        }
        return shown
    }
}

private struct MovingShadow {
    private var plan: LoomShadowPlan?
    private var opacity, radius: Track<Double>
    private var offset: Track<CGPoint>

    init(_ plan: LoomShadowPlan?) {
        self.plan = plan
        opacity = Track(Double(plan?.opacity ?? 0))
        radius = Track(Double(plan?.radius ?? 0))
        offset = Track(CGPoint(x: plan?.offset.width ?? 0, y: plan?.offset.height ?? 0))
    }

    var running: Bool { opacity.running || radius.running || offset.running }

    func value(at time: Double) -> LoomShadowPlan? {
        guard var shown = plan else { return nil }
        let place = offset.value(at: time)
        (shown.opacity, shown.radius, shown.offset) = (min(1, max(0, Float(opacity.value(at: time)))), CGFloat(max(0, radius.value(at: time))), CGSize(width: place.x, height: place.y))
        return shown
    }

    mutating func aim(_ next: LoomShadowPlan?, _ curve: LoomCurve?, fading: LoomCurve?, at time: Double, keeps: Bool, tail: Double) -> LoomShadowPlan? {
        guard plan != nil || next != nil else { return nil }
        let strength = opacity.aim(Double(next?.opacity ?? 0), fading, at: time, keeps: keeps, tail: tail)
        guard var shown = next ?? (opacity.running ? plan : nil) else {
            self = MovingShadow(nil)
            return nil
        }
        let glide = plan == nil ? nil : curve
        plan = shown
        let place = offset.aim(CGPoint(x: shown.offset.width, y: shown.offset.height), glide, at: time, keeps: keeps, tail: tail)
        shown.offset = CGSize(width: place.x, height: place.y)
        shown.radius = max(0, CGFloat(radius.aim(Double(shown.radius), glide, at: time, keeps: keeps, tail: tail)))
        shown.opacity = min(1, max(0, Float(strength)))
        return shown
    }
}

private struct PathTrack {
    let frames: [PathFrame]
    let segments: LoomKeyframeSegments
    let discrete: Bool

    init?(_ k: LoomKeyframes) {
        guard let values = k.lists["path"], values.count >= 2 else { return nil }
        var decoded: [PathFrame] = []
        for value in values {
            guard let data = value.asString, let frame = PathFrame(data) else { return nil }
            decoded.append(frame)
        }
        frames = decoded
        segments = LoomKeyframeSegments(count: decoded.count, in: k, named: "path")
        let first = decoded[0].content
        discrete = decoded.dropFirst().contains {
            $0.content.verbs != first.verbs || $0.content.points.count != first.points.count
        }
    }

    func sample(_ progress: Double) -> PathFrame? {
        guard progress.isFinite else { return nil }
        if discrete {
            let index = Int(min(1, max(0, progress)) * Double(frames.count))
            return frames[min(index, frames.count - 1)]
        }
        guard let part = segments.sample(at: progress), part.fraction.isFinite else { return nil }
        return frames[part.from].blended(frames[part.to], part.fraction)
    }
}

private struct RectMaskTrack {
    let frames: [CGRect]
    let segments: LoomKeyframeSegments

    init?(_ keyframes: LoomKeyframes) {
        guard let frames = LoomKeyframeGeometryMath.maskRects(keyframes) else { return nil }
        self.frames = frames
        segments = LoomKeyframeSegments(count: frames.count, in: keyframes, named: "maskRect")
    }

    func sample(_ progress: Double?) -> LoomKeyframeMask? {
        guard let progress else { return frames.last.map { LoomKeyframeMask(rect: $0) } }
        guard let part = segments.sample(at: progress), part.fraction.isFinite else { return nil }
        let from = frames[part.from], to = frames[part.to], share = CGFloat(part.fraction)
        func mix(_ a: CGFloat, _ b: CGFloat) -> CGFloat { a + (b - a) * share }
        let rect = CGRect(x: mix(from.minX, to.minX), y: mix(from.minY, to.minY),
                          width: mix(from.width, to.width), height: mix(from.height, to.height))
        return LoomKeyframeMask(rect: rect)
    }
}

private struct MatrixTrack {
    let frames: [LoomTransform3D]
    let xs: [Double]?, ys: [Double]?
    let segments: LoomKeyframeSegments

    init?(_ k: LoomKeyframes) {
        guard let list = k.lists["matrix"] else { return nil }
        let frames = list.compactMap { LoomTransform3D(loom: $0) }
        func offsets(_ name: String) -> [Double]? { k.values[name].flatMap { $0.count == frames.count ? $0 : nil } }
        self.frames = frames
        (xs, ys) = (offsets("x"), offsets("y"))
        segments = LoomKeyframeSegments(count: frames.count, in: k, named: "matrix")
    }

    func apply(to turn: inout Turn, at progress: Double) {
        guard let part = segments.sample(at: progress) else { return }
        let frame = frames[part.from].interpolated(to: frames[part.to], by: CGFloat(part.fraction))
        turn.matrix = turn.matrix.map { frame.concatenating($0) } ?? frame
        if let xs { turn.x += xs[part.from].blended(xs[part.to], part.fraction) }
        if let ys { turn.y += ys[part.from].blended(ys[part.to], part.fraction) }
    }
}

private extension LoomKeyframes {
    var movesShape: Bool { lists["path"] != nil || values.keys.contains(where: Self.shapeTracks.contains) }

    func reveal(_ e: Element, at progress: Double) -> TextReveal? {
        guard e.kind == .text, e.style.counter.isEmpty, ElementMask.isAbsent(e), let counts = values["reveal"], let from = counts.first, let to = counts.last else { return nil }
        return TextReveal(from: from, to: to, progress: progress)
    }

    func hold(_ e: Element, _ look: inout Shown) {
        look.revealMask = ElementMask.isAbsent(e) ? LoomKeyframeMask(resting: self, in: look.maskSpace, smooth: look.radii.isSmooth) : nil
        if look.revealMask == nil { look.reveal = reveal(e, at: 1) }
    }
}

private final class DesktopKeyframes {
    let mask: LoomKeyframeMaskPlan?
    let rectMask: RectMaskTrack?
    let matrices: MatrixTrack?
    let movesMask: Bool
    let reveals: Bool
    let path: PathTrack?
    let source: LoomKeyframes
    let onlyOpacityAndRectMask: Bool
    let turnsForever: Bool
    private let onlyNumbers: Bool
    let clock: LoomKeyframeClock
    let tracks: [String: LoomKeyframeTrack]
    let fill: KeyframeFill?
    let gradientColors: GradientTrack<ColorRef?>?
    let gradientStops: GradientTrack<Double>?
    let gradientAngle: LoomKeyframeTrack?
    let letters: LoomLetterTrack?
    private let blurLimit: Double
    private var retiming: LoomKeyframeRetiming?
    private let loops: Bool
    private var pause = LoomPausedLoop()

    init(_ frames: LoomKeyframes, limits: LoomMotionLimits, for element: Element, at now: Double, mediaOffset: Double, on clock: (Double) -> Double) {
        let k = limits.limited(frames)
        let limit = Double(limits.blurLimit)
        blurLimit = limit
        rectMask = RectMaskTrack(k)
        matrices = MatrixTrack(k)
        let isSampled = k.sampled && k.canBeSampled(scrubbed: element.style.scrub != nil)
        retiming = isSampled && k.followsTimeline ? element.timelineAncestor.map { LoomKeyframeRetiming(by: $0) } : nil
        loops = !isSampled && LoomInactivePausePolicy.repeatsForever(repeatCount: k.repeatCount, repeatDuration: 0)
        movesMask = ElementMask.isPath(element) && k.movesShape
        reveals = k.values["reveal"] != nil
        path = movesMask || !element.style.pathData.isEmpty ? PathTrack(k) : nil
        gradientColors = GradientTrack<ColorRef?>(k, name: "gradientColors") { list in
            let colors = list.map { ColorRef($0) }
            return colors.count == 1 ? colors + colors : colors
        }
        gradientStops = GradientTrack<Double>(k, name: "gradientStops") { list in list.map { $0.asDouble ?? 0 } }
        gradientAngle = k.values["startAngle"].flatMap { values in
            values.count >= 2 ? LoomKeyframeTrack(values, in: k, named: "startAngle") : nil
        }
        fill = k.colors.isEmpty ? nil : KeyframeFill(k, for: element)
        source = frames
        onlyOpacityAndRectMask = !k.sampled && k.timeline == nil && k.copies == nil &&
            k.colors.isEmpty && k.params.isEmpty && k.events.isEmpty &&
            k.values.keys.allSatisfy { $0 == "opacity" } &&
            k.lists.keys.allSatisfy { $0 == "maskRect" }
        turnsForever = loops && k.timeline == nil && k.copies == nil &&
            k.colors.isEmpty && k.params.isEmpty && k.events.isEmpty &&
            k.values.keys.allSatisfy { $0 == "rotation" || $0 == "opacity" } &&
            k.lists.keys.allSatisfy { $0 == "maskRect" }
        self.clock = LoomKeyframeClock(k, from: now, mediaOffset: mediaOffset, on: clock)
        var names = ["x", "y", "rotation", "scale", "scaleX", "scaleY", "opacity", "cornerRadius", "width", "height", "blur"]
        if element.style.shadow > 0 || !element.style.shadowStyle.isNull { names.append("shadowOpacity") }
        let isPath = !element.style.pathData.isEmpty
        let isSvg = element.kind == .svg && element.style.vector != nil
        let isBorder = LoomBoxBorder.usesStroke(element)
        if movesMask || isPath || isSvg || isBorder {
            let hasDash = !element.style.dash.isNull || (isSvg && element.style.vector?.content.nodes.contains { $0.dashCount > 0 } == true)
            names += LoomKeyframes.shapeTracks.filter { hasDash || $0 != "lineDashPhase" }
        }
        mask = ElementMask.isAbsent(element) ? LoomKeyframeMaskPlan(k) : nil
        let channels = names.reduce(into: mask?.samples ?? [:]) { $0[$1] = k.track($1, maximumBlur: limit) }
        tracks = channels
        onlyNumbers = !k.sampled && k.timeline == nil && k.colors.isEmpty && k.lists.isEmpty && k.params.isEmpty && k.events.isEmpty &&
            k.values.keys.allSatisfy { channels[$0] != nil }
        letters = LoomLetterTrack(k, for: element, isSampled: isSampled, y: channels["y"])
    }

    var isPaused: Bool { pause.isPaused }

    func follow(_ pauses: Bool, at now: Double) { pause.follow(pauses && loops, at: now) }

    private func progress(at now: Double) -> Double? { clock.progress(at: pause.time(at: now)) }

    func isPlayed(at now: Double) -> Bool { progress(at: now) == nil && retiming?.isRunning != true }

    func rest(at now: Double) -> Double? {
        guard onlyNumbers, let progress = progress(at: now) else { return nil }
        var end = 1.0
        for track in tracks.values {
            guard let rest = track.rest(from: progress) else { return nil }
            end = min(end, rest)
        }
        return clock.wait(for: end, at: pause.time(at: now))
    }

    func apply(_ e: Element, to look: inout Shown, palette: Palette, at now: Double, host: Double, ends: Bool) -> Bool {
        let scrub = e.style.scrub.map { Double($0) }, own = scrub ?? progress(at: now)
        let plays = play(e, to: &look, palette: palette, at: own)
        var moment = own.map { LoomKeyframeMoment.own($0) }
        if var timed = retiming {
            moment = timed.moment(at: host, duration: clock.duration, ends: ends, own: own)
            retiming = timed
        }
        let moves = move(e, to: &look, at: moment, own: own)
        return scrub == nil && (plays || moves)
    }

    private func move(_ e: Element, to look: inout Shown, at moment: LoomKeyframeMoment?, own: Double?) -> Bool {
        func sample(_ name: String) -> Double? { tracks[name].flatMap { moment?.value(of: $0) } }
        if let value = sample("opacity") { look.opacity = min(1, max(0, value)) }
        if let value = sample("x") { look.turn.x = e.mirroredInParent ? -value : value }
        if let value = sample("y") { look.turn.y = value }
        if let letters, let moment = letters.isSampled ? moment : own.map({ .own($0) }) {
            look.letters = letters.shown(at: moment, opacity: look.opacity)
            if look.letters?.copies.isEmpty == false { look.opacity = 1 }
            return true
        }
        return moment != nil && !tracks.isEmpty
    }

    private func play(_ e: Element, to look: inout Shown, palette: Palette, at progress: Double?) -> Bool {
        look.rectMask = rectMask?.sample(progress)
        guard let u = progress else {
            if mask != nil || reveals { source.hold(e, &look) }
            return false
        }
        if gradientColors != nil || gradientStops != nil || gradientAngle != nil,
           let gradient = e.style.gradient.fields, let count = gradient["colors"]?.asList?.count, count > 0 {
            #if !LOOM_ANDROID_DEMO
            if let angle = gradientAngle?.value(at: u), angle.isFinite, gradient["type"]?.asString == "conic" {
                look.gradientAngle = angle
            }
            #endif
            look.gradientColors = gradientColors?.sample(u, count: max(2, count)) { a, b, t in
                palette.ink(a, "clear").mixed(palette.ink(b, "clear"), t)
            }
            look.gradientStops = gradientStops?.sample(u, count: max(2, count)) { a, b, t in a + (b - a) * t }
        }
        let shape = path?.sample(u), reveal = reveals ? source.reveal(e, at: u) : nil
        if let shape, !movesMask { look.pathFrame = shape }
        guard look.rectMask != nil || shape != nil || fill != nil || reveal != nil || matrices != nil || !tracks.isEmpty || look.gradientColors != nil || look.gradientStops != nil || look.gradientAngle != nil else { return false }
        func sample(_ name: String) -> Double? {
            guard let value = tracks[name]?.value(at: u), value.isFinite else { return nil }
            return value
        }
        if movesMask {
            let trim = StrokeTrim(start: sample("strokeStart") ?? 0, end: sample("strokeEnd") ?? 1)
            look.pathMask = PathMaskFrame(path: shape, width: sample("lineWidth").map { max(0, $0) }, trim: trim)
        }
        let isPath = !e.style.pathData.isEmpty
        let isSvg = e.kind == .svg && e.style.vector != nil
        let isBorder = LoomBoxBorder.usesStroke(e)
        if isPath || isSvg || isBorder {
            if let value = sample("lineWidth") {
                if isPath { look.border = max(0, value) } else { look.strokeWidth = max(0, value) }
            }
            look.dashPhase = sample("lineDashPhase")
            let start = sample("strokeStart"), end = sample("strokeEnd")
            if start != nil || end != nil {
                let base = isPath || isSvg ? StrokeTrim(e.style.stroke) : StrokeTrim(start: 0, end: 1)
                let trim = look.pathStroke ?? base
                look.pathStroke = StrokeTrim(start: start ?? trim.start, end: end ?? trim.end)
            }
        }
        if let value = sample("blur") { look.blur = min(blurLimit, max(0, value)) }
        if let value = sample("shadowOpacity") { look.shadowOpacity = min(1, max(0, value)) }
        if let value = sample("rotation") { look.turn.angle = value }
        let scale = sample("scale")
        if let value = sample("scaleX") ?? scale { look.turn.sx = e.style.flipsForRightToLeft ? -value : value }
        if let value = sample("scaleY") ?? scale { look.turn.sy = value }
        matrices?.apply(to: &look.turn, at: u)
        look.frame = LoomKeyframeSizes.frame(look.frame, width: sample("width"), height: sample("height"), anchor: e.style.transformAnchor, movesAnchor: e.style.anchor.isNull)
        if let mask, ElementMask.isAbsent(e) {
            look.revealMask = mask.shown(at: u, in: look.maskSpace, smooth: look.radii.isSmooth)
        } else {
            look.reveal = reveal
        }
        if let value = sample("cornerRadius") { look.radii = Radii(max(0, value), isSmooth: look.radii.isSmooth) }
        if let ink = fill?.ink(at: u, palette: palette) {
            if e.kind == .divider { look.dividerInk = ink }
            else { look.fill.ink = ink }
        }
        return true
    }
}

final class Animations {
    var limits = LoomMotionLimits.trusted

    struct Scrolled {
        var moved = false
        var carry = CGPoint.zero
        var slide = CGPoint.zero
    }

    private struct Slide {
        weak var element: Element?
        var track = Track(CGPoint.zero)
        var paint = 0
    }

    struct Known { fileprivate let motion: Motion? }

    fileprivate final class Motion {
        let link: ElementLink
        let host: ObjectIdentifier?
        var frames: DesktopKeyframes?
        var settling: SettlingKeyframes?
        var paint = 0
        var rest: Rest?
        var kept: (rest: Rest, look: KeptLook)?
        var stamp: UInt32?
        var lent = false
        var lands = false
        var played: Rest?
        var shownOpacity: Double?
        var arrival: Int?
        var center: Track<CGPoint>, size: Track<CGSize>, opacity: Track<Double>, turn: Track<Turn>
        var radii: Track<Radii>, fill: Track<Tone>, border: Track<Double>, edge: Track<Tone>, blur: Track<Double>
        var path: MorphingPath, stroke: Track<StrokeTrim>, sides: Track<[CGRect]>, shadow: MovingShadow

        init(_ e: Element, _ look: Shown, blurLimit: Double) {
            link = e.link
            host = e.layoutParent.map(ObjectIdentifier.init)
            center = Track(CGPoint(x: look.frame.midX, y: look.frame.midY))
            size = Track(look.frame.size)
            opacity = Track(look.opacity)
            turn = Track(look.turn)
            radii = Track(look.radii)
            fill = Track(look.fill)
            border = Track(look.border)
            edge = Track(look.edge)
            blur = Track(Look.blur(e, limit: blurLimit))
            path = MorphingPath(e.style.pathData)
            stroke = Track(StrokeTrim(e.style.stroke))
            sides = Track(Insets(borderSides: e.style.borderSides).borderRects(in: look.frame.size))
            shadow = MovingShadow(look.shadow)
        }

        var origin: CGPoint { CGPoint(x: center.target.x - size.target.width / 2, y: center.target.y - size.target.height / 2) }

        func look(_ model: Shown, at time: Double) -> Shown {
            var out = model
            if size.running || center.running {
                let size = size.value(at: time), middle = center.value(at: time)
                out.frame = CGRect(x: middle.x - size.width / 2, y: middle.y - size.height / 2, width: size.width, height: size.height)
            }
            out.opacity = max(0, min(1, opacity.value(at: time)))
            out.turn = turn.value(at: time)
            out.radii = radii.value(at: time)
            out.fill = fill.value(at: time)
            out.border = max(0, border.value(at: time))
            out.edge = edge.value(at: time)
            if blur.running { out.blur = max(0, blur.value(at: time)) }
            out.pathFrame = path.value(at: time)
            if sides.running { out.sides = sides.value(at: time) }
            out.shadow = shadow.value(at: time)
            if stroke.running { out.pathStroke = stroke.value(at: time) }
            return out
        }

        func look(for rest: Rest) -> KeptLook? { kept.flatMap { $0.rest.looks(like: rest) ? $0.look : nil } }

        func plays(_ rest: Rest) -> Bool { frames != nil || settling != nil || stamp != rest.stamp }

        var running: Bool { center.running || size.running || dressing }

        var dressing: Bool {
            opacity.running || turn.running || radii.running || fill.running || border.running || edge.running || blur.running || path.running || stroke.running || sides.running || shadow.running
        }
    }

    private final class Timing {
        weak var element: Element?
        let link: ElementLink
        var clock: ViewClock
        var paint: Int

        init(_ e: Element, clock: ViewClock, paint: Int) {
            element = e
            link = e.link
            self.clock = clock
            self.paint = paint
        }
    }

    private let timed: Set<Int32>
    private var timings: [ObjectIdentifier: Timing] = [:]

    struct Rest: Equatable {
        let frame: CGRect, stamp: UInt32, palette: Int, pressed: Bool, hovered: Bool, rightToLeft: Bool, mirrored: Bool

        func looks(like other: Rest) -> Bool {
            stamp == other.stamp && frame.size == other.frame.size && palette == other.palette && pressed == other.pressed && hovered == other.hovered
                && rightToLeft == other.rightToLeft && mirrored == other.mirrored
        }
    }

    private let nodes: [Bool]
    private var motions: [ObjectIdentifier: Motion] = [:] { didSet { latest = nil } }
    private var latest: (id: ObjectIdentifier, motion: Motion?)?
    private var offsets: [ObjectIdentifier: CGPoint] = [:]
    private var lastOffsets: [ObjectIdentifier: CGPoint] = [:]
    private var paint = 0
    private var painted = 0
    private var time = 0.0
    private var still = false
    private var tracking = false
    private(set) var lending = false
    private var update: (curve: LoomCurve, onlyMoves: Bool)?
    private var nextUpdate: (curve: LoomCurve, onlyMoves: Bool)?
    private var left: [ObjectIdentifier: (element: Element, frame: CGRect)] = [:]
    private var size = CGSize.zero
    var shifts: [ObjectIdentifier: (element: Element, carried: CGPoint, slid: CGPoint)] = [:]
    private var slides: [ObjectIdentifier: Slide] = [:]
    private let matching: Set<Int32>
    private var matched = LoomMatchedViews<(frame: CGRect, radii: Radii)>()
    private var carriers: Set<ObjectIdentifier> = []
    var scrolled = Scrolled()
    private(set) var lag = 0.0
    private var mediaOffset = 0.0
    private var tail = 0.0
    private var pace: Pace?
    weak var reordered: Element?
    var holdsStill: ((Element) -> Bool)?
    var pausedLoops: () -> ((Element) -> Bool)? = { nil }
    private var pausesHere: ((Element) -> Bool)?

    init(_ document: Document) {
        nodes = document.uses(.animation, .colorAnimation, .keyframes, .matchedGeometry) ? document.memoized("animatedNodes") {
            let covered = document.nodes(using: .animation, .colorAnimation, .keyframes, .matchedGeometry)
            return document.nodes.indices.map { covered.contains(Int32($0)) }
        } : []
        matching = document.uses(.matchedGeometry) ? document.memoized("matchedNodes") { document.nodes(using: .matchedGeometry) } : []
        timed = document.uses(.speed, .timeOffset, .beginTime) ? document.memoized("timedNodes") { document.nodes(using: .speed, .timeOffset, .beginTime) } : []
    }

    private func owns(_ e: Element) -> Bool { nodes.indices.contains(Int(e.node)) && nodes[Int(e.node)] }

    func covers(_ e: Element) -> Bool { owns(e) || lending && (found(e) != nil || left[ObjectIdentifier(e)] != nil) }

    func leaves(_ e: Element) -> Bool { !covers(e) && (timed.isEmpty || !timed.contains(e.node)) }

    func lend(_ curve: LoomCurve, onlyMoves: Bool) {
        nextUpdate = (nextUpdate.map { $0.curve.duration > curve.duration ? $0.curve : curve } ?? curve, onlyMoves && nextUpdate?.onlyMoves != false)
    }

    func leave(_ e: Element, _ frame: CGRect) {
        if left[ObjectIdentifier(e)] == nil { left[ObjectIdentifier(e)] = (e, frame) }
        lending = true
    }

    func record(_ e: Element, _ look: Shown) {
        let motion = motion(of: e) ?? left(e, look) ?? track(e, look)
        guard !owns(e) else { return }
        (motion.lent, lending) = (true, true)
    }

    func follow(_ e: Element) {
        guard !timed.isEmpty, timed.contains(e.node) else { return }
        let id = ObjectIdentifier(e), now = e.layoutParent.map { local($0, time) } ?? time
        if let timing = timings[id], timing.element === e, timing.link === e.link {
            timing.paint = paint
            timing.clock.follow(e.style, at: now)
        } else {
            timings[id] = Timing(e, clock: ViewClock(e.style, at: now, limits: limits), paint: paint)
        }
    }

    func stands(_ e: Element) -> Bool {
        guard !timed.isEmpty else { return false }
        return sequence(first: e, next: { $0.layoutParent }).contains { timed.contains($0.node) && ViewClock.stands($0.style) }
    }

    func clock(_ e: Element, at time: Double) -> Double { local(e, time - lag) }

    func repeating(_ delay: Double, through last: Double, _ body: () -> Void) {
        let outer = (lag, tail)
        (lag, tail) = (lag + delay, tail + max(0, last))
        body()
        (lag, tail) = outer
    }

    func trail(_ e: Element, _ now: Double) -> Double { tail == 0 ? 0 : max(0, now - local(e, time - tail)) }

    private func local(_ e: Element, _ time: Double) -> Double {
        guard !timed.isEmpty else { return time }
        let outer = e.layoutParent.map { local($0, time) } ?? time
        guard timed.contains(e.node), let timing = timings[ObjectIdentifier(e)], timing.element === e else { return outer }
        return timing.clock.time(at: outer)
    }

    func shift(_ e: Element, carried: CGPoint, slid: CGPoint) {
        let known = shifts[ObjectIdentifier(e)]
        shifts[ObjectIdentifier(e)] = (e, carried + (known?.carried ?? .zero), slid + (known?.slid ?? .zero))
    }

    func matches(_ e: Element) -> Bool { !matching.isEmpty && lag == 0 && matching.contains(e.node) && !e.style.matchedGeometry.isEmpty }

    func note(_ e: Element, _ frame: CGRect, _ radii: Radii) { matched.note(e, (frame: frame, radii: radii)) }

    func arrive(_ e: Element, in place: Affine, _ model: @autoclosure () -> Shown) -> Bool {
        guard lag == 0, matching.contains(e.node), motion(of: e) == nil, left[ObjectIdentifier(e)] == nil,
              curves(e.style).move != nil, let old = matched.take(e.style.matchedGeometry), let back = place.inverse else { return false }
        var look = model()
        look.frame = back.bounds(old.frame).offsetBy(dx: -CGFloat(look.turn.x), dy: -CGFloat(look.turn.y))
        look.radii = old.radii
        track(e, look).arrival = paint
        return true
    }

    var matchesViews: Bool { !matching.isEmpty }

    func isTaken(_ e: Element) -> Bool { matching.contains(e.node) && matched.isTaken(e) }

    func match(in root: Element, leaving: Bool) {
        if !matching.isEmpty { matched.begin(root, leaving: leaving) }
    }

    func begin(at time: Double, mediaOffset: Double, size: CGSize, tracking: Bool) {
        self.mediaOffset = mediaOffset
        if !slides.isEmpty { slides = slides.filter { $0.value.element != nil } }
        if painted < motions.count { motions = motions.filter { $0.value.paint == paint } }
        if !timings.isEmpty { timings = timings.filter { $0.value.paint == paint } }
        painted = 0
        paint += 1
        still = size != self.size
        self.tracking = tracking
        self.time = time
        self.size = size
        pausesHere = pausedLoops()
        swap(&offsets, &lastOffsets)
        offsets.removeAll(keepingCapacity: true)
        scrolled = Scrolled()
        (update, nextUpdate) = (nextUpdate, nil)
        if lending { lending = !left.isEmpty || motions.values.contains { $0.lent } }
    }

    func end() {
        (update, left, shifts, carriers) = (nil, [:], [:], [])
    }

    var isChanging: Bool { update != nil }

    func displaces(_ e: Element) -> Bool { lending && (!left.isEmpty && left[ObjectIdentifier(e)] != nil || moves(e)) }

    func moves(_ e: Element) -> Bool { found(e).map { $0.center.running || $0.size.running || $0.turn.running } ?? false }
    func slid(_ e: Element) -> CGPoint {
        guard let motion = motion(of: e), motion.center.running || motion.size.running else { return .zero }
        let time = clock(e, at: time), center = motion.center.value(at: time), size = motion.size.value(at: time)
        return CGPoint(x: center.x - size.width / 2, y: center.y - size.height / 2) - motion.origin
    }
    func blurs(_ e: Element) -> Bool { found(e)?.blur.running == true }
    func slides(_ e: Element) -> Bool { found(e)?.center.running == true }

    func land(_ e: Element) {
        left[ObjectIdentifier(e)] = nil
        guard let motion = motions[ObjectIdentifier(e)] else { return }
        (motion.lands, motion.rest, motion.played) = (true, nil, nil)
    }

    func forget(_ e: Element) {
        if motions.removeValue(forKey: ObjectIdentifier(e))?.paint == paint { painted -= 1 }
        left[ObjectIdentifier(e)] = nil
        e.children.forEach(forget)
    }

    func enter(_ e: Element) -> Bool {
        let id = ObjectIdentifier(e)
        offsets[id] = e.scrollOffset
        scrolled = Scrolled(moved: lastOffsets[id].map { $0 != e.scrollOffset } ?? false)
        guard !shifts.isEmpty || !slides.isEmpty else { return false }
        var slide = slides[id].flatMap { $0.element === e ? $0 : nil } ?? Slide(element: e)
        let time = clock(e, at: time)
        if let shift = shifts[id] {
            (scrolled.moved, scrolled.carry) = (false, shift.carried)
            if slide.paint != paint {
                slide.paint = paint
                if shift.slid != .zero { slide.track = Track(slide.track.value(at: time) - shift.slid) }
            }
        }
        scrolled.slide = lag > 0 ? slide.track.value(at: time) : slide.track.aim(.zero, still || tracking ? nil : update?.curve, at: time, tail: trail(e, time))
        slides[id] = slide.track.running ? slide : nil
        return slide.track.running
    }

    private func isCarried(_ e: Element) -> Bool {
        sequence(first: e, next: \.parent).dropFirst().prefix { !$0.kind.isScroll }.contains { carriers.contains(ObjectIdentifier($0)) }
    }

    private func found(_ e: Element) -> Motion? {
        let id = ObjectIdentifier(e)
        if let latest, latest.id == id { return latest.motion }
        let motion = motions[id]
        latest = (id, motion)
        return motion
    }

    private func motion(of e: Element) -> Motion? {
        guard let motion = found(e), motion.link === e.link, e.layoutParent == nil || motion.host == e.layoutParent.map(ObjectIdentifier.init) else { return nil }
        return motion
    }

    private func track(_ e: Element, _ look: Shown) -> Motion {
        let made = Motion(e, look, blurLimit: Double(limits.blurLimit))
        keep(made)
        if let old = motions.updateValue(made, forKey: ObjectIdentifier(e)), old.paint == paint { painted -= 1 }
        latest = (ObjectIdentifier(e), made)
        return made
    }

    private func left(_ e: Element, _ look: Shown) -> Motion? {
        guard let place = left[ObjectIdentifier(e)] else { return nil }
        var old = look
        (old.frame, old.radii) = (place.frame, Radii(e.style, place.frame.size))
        let made = track(e, old)
        made.lent = true
        return made
    }

    private func keep(_ motion: Motion) {
        if motion.paint != paint { painted += 1 }
        motion.paint = paint
    }

    func known(_ e: Element) -> Known { Known(motion: motion(of: e)) }

    func rests(_ known: Known, _ rest: Rest) -> Bool {
        guard tail == 0, let motion = known.motion, motion.rest == rest else { return false }
        keep(motion)
        return true
    }

    func cycles(_ e: Element, _ rest: Rest) -> Bool {
        guard timed.isEmpty, let motion = motion(of: e), motion.played == rest, motion.frames != nil, motion.settling == nil, !motion.running else { return false }
        keep(motion)
        return true
    }

    func play(_ e: Element, _ rest: Rest, opacity: Double) {
        guard let motion = found(e) else { return }
        motion.played = rest
        if lag == 0 { motion.shownOpacity = opacity }
    }

    func shownOpacity(of e: Element) -> Double? {
        guard let motion = motion(of: e), motion.paint == paint else { return nil }
        return motion.shownOpacity
    }

    func canSleepWhenCulled(_ e: Element) -> Bool {
        guard let motion = found(e), !motion.running, motion.settling == nil else { return false }
        return motion.frames?.onlyOpacityAndRectMask == true
    }

    func turnsInPlace(_ e: Element) -> Bool {
        guard let motion = found(e), !motion.running, motion.settling == nil else { return false }
        return motion.frames?.turnsForever == true
    }

    func pausesLoops(_ e: Element) -> Bool { pausesHere?(e) == true }

    func isPaused(_ e: Element) -> Bool {
        guard pausesHere != nil, let motion = found(e), !motion.running, motion.settling == nil else { return false }
        return motion.frames?.isPaused == true
    }

    func pause(of e: Element) -> Double? {
        guard timed.isEmpty, lag == 0, let motion = motions[ObjectIdentifier(e)], !motion.running, motion.settling == nil else { return nil }
        return motion.frames?.rest(at: time)
    }

    func settle(_ e: Element, _ rest: Rest) {
        let id = ObjectIdentifier(e)
        guard let motion = found(e) else { return }
        guard owns(e) else {
            motions[id] = nil
            painted -= 1
            return
        }
        if lag == 0 { motion.shownOpacity = nil }
        guard timed.isEmpty, tail == 0 else { return }
        let played = motion.frames.map { $0.isPlayed(at: time) } ?? (e.style.keyframes == nil)
        motion.rest = played && !motion.running && motion.settling == nil ? rest : nil
    }

    private func pace(_ curve: LoomCurve?, from start: Double) -> Pace? {
        guard let curve else { return nil }
        if let pace, pace.start == start, pace.curve == curve { return pace }
        let made = Pace(curve, from: start)
        pace = made
        return made
    }

    func curves(_ s: ElementStyle) -> (move: LoomCurve?, dress: LoomCurve?) {
        guard !still, !tracking, s.animation > 0 || update != nil else { return (nil, nil) }
        let curve = limits.limited(LoomCurve.matched(styleCurve: s.animation > 0 ? s.animationCurve : nil, styleDuration: s.animation, limit: limits.duration, updateCurve: update?.curve, updateDuration: update?.curve.duration ?? 0))
        return (curve, s.animation > 0 || update?.onlyMoves == false ? curve : nil)
    }

    func shown(_ e: Element, _ known: Known, _ rest: Rest, palette: Palette, reduced: Bool, _ model: () -> Shown) -> (look: Moving, running: Bool) {
        let s = e.style, now = self.time, played = clock(e, at: now), host = now - lag + mediaOffset, ends = lag == 0 && tail == 0
        let pauses = pausesLoops(e)
        if let frames = known.motion?.frames, pauses != frames.isPaused { frames.follow(pauses, at: local(e, now)) }
        let isPaused = pauses && sequence(first: e, next: { $0.layoutParent }).contains { motions[ObjectIdentifier($0)]?.frames?.isPaused == true }
        let time = isPaused ? Double.infinity : played
        func present(_ motion: Motion, _ model: Shown, running: Bool) -> (Moving, Bool) {
            guard !reduced else {
                (motion.frames, motion.settling, motion.stamp) = (nil, nil, nil)
                guard s.scrub == nil, let frames = s.keyframes else { return (Moving(model), running) }
                var held = model
                frames.hold(e, &held)
                return (Moving(held), running)
            }
            guard motion.plays(rest) else { return (Moving(model), running) }
            var output = model
            if motion.settling?.apply(to: &output, at: time) == false { motion.settling = nil }
            if motion.stamp != rest.stamp, motion.frames?.source != s.keyframes || motion.frames?.movesMask == false && ElementMask.isPath(e) && s.keyframes?.movesShape == true {
                if let old = motion.frames {
                    var left = output
                    motion.settling = !still && !isPaused && old.apply(e, to: &left, palette: palette, at: played, host: host, ends: false) ? SettlingKeyframes(leaving: old.source, limits: limits, shown: left, at: time) : nil
                    output = model
                    _ = motion.settling?.apply(to: &output, at: time)
                }
                motion.frames = s.keyframes.map { DesktopKeyframes($0, limits: limits, for: e, at: now, mediaOffset: mediaOffset) { local(e, $0) } }
                motion.frames?.follow(pauses, at: local(e, now))
            }
            motion.stamp = rest.stamp
            let playing = motion.frames?.apply(e, to: &output, palette: palette, at: played, host: host, ends: ends) == true
            return (Moving(output), playing || motion.settling != nil || running)
        }
        let first = known.motion == nil ? model() : nil
        guard let motion = known.motion ?? first.flatMap({ left(e, $0) }), !motion.lands else {
            let look = first ?? model(), made = track(e, look)
            if known.motion?.lands == true { made.stamp = rest.stamp }
            return present(made, look, running: made.running)
        }
        keep(motion)
        motion.rest = nil
        guard lag == 0 else { return present(motion, motion.look(model(), at: time), running: motion.running) }
        let tail = trail(e, time)
        let lands = still || tracking || isPaused, own = s.animation > 0
        let curve = lands ? nil : curves(s).move
        if owns(e) { motion.lent = !own && (curve != nil || motion.lent && motion.running) }
        let keeps = motion.lent && !lands
        let center = CGPoint(x: rest.frame.midX, y: rest.frame.midY)
        let arrives = motion.arrival == paint, slides = reordered != nil && e.layoutParent === reordered
        if !arrives, slides || scrolled.moved && (e.layoutParentKind == .list || e.layoutParentKind == .hlist) { motion.center.carry(to: center) }
        if !arrives, scrolled.carry != .zero, !motion.origin.isNear(rest.frame.origin), !isCarried(e) {
            let carried = motion.center.target + scrolled.carry
            motion.center.carry(to: carried.isNear(center) ? center : carried)
            carriers.insert(ObjectIdentifier(e))
        }
        let hollow = curve != nil && !arrives && motion.lent && motion.origin.isNear(rest.frame.origin) && !motion.running && (e.renderObject as? Look).map { $0.isPlain && $0.isFrameOnly } == true
        let slide = hollow || holdsStill?(e) == true ? nil : curve
        let size = motion.size.aim(rest.frame.size, pace: pace(slide, from: time), at: time, keeps: keeps, tail: tail), middle = motion.center.aim(center, pace: pace(slide, from: time), at: time, keeps: keeps, tail: tail)
        let moves = motion.size.running || motion.center.running
        let frame = moves ? CGRect(x: middle.x - size.width / 2, y: middle.y - size.height / 2, width: size.width, height: size.height) : rest.frame
        if let kept = motion.look(for: rest) {
            let shown = Moving(kept, frame)
            return motion.plays(rest) ? present(motion, shown.shown, running: moves) : (shown, moves)
        }
        let look = first ?? model()
        var out = look
        out.frame = frame
        let dress = lands ? nil : curves(s).dress
        if first != nil, look.shadow == nil, s.borderSides.isNull {
            (out.opacity, out.border) = (max(0, min(1, look.opacity)), max(0, look.border))
            out.radii = motion.radii.aim(look.radii, arrives ? curve : dress, at: time, keeps: keeps, tail: tail)
            let dressing = motion.radii.running
            motion.kept = dressing ? nil : (rest, KeptLook(out))
            return present(motion, out, running: moves || dressing)
        }
        let recolor = lands ? nil : s.colorCurve ?? dress
        let state = look.fill.state || motion.fill.target.state
        let hover = still || isPaused || s.animation <= 0 ? nil : LoomCurve(kind: .timing("easeOut"), duration: limits.seconds(s.animation), delay: 0)
        out.opacity = max(0, min(1, motion.opacity.aim(look.opacity, dress, at: time, keeps: keeps, tail: tail)))
        if motion.turn.running || motion.turn.target != look.turn { out.turn = motion.turn.aim(look.turn, dress, at: time, keeps: keeps, tail: tail) }
        out.radii = motion.radii.aim(look.radii, arrives ? curve : dress, at: time, keeps: keeps, tail: tail)
        out.fill = motion.fill.aim(look.fill, state ? hover : recolor, at: time, keeps: keeps, tail: tail)
        out.border = max(0, motion.border.aim(look.border, dress, at: time, keeps: keeps, tail: tail))
        out.edge = motion.edge.aim(look.edge, recolor, at: time, keeps: keeps, tail: tail)
        let blur = motion.blur.aim(Look.blur(e, limit: Double(limits.blurLimit)), dress, at: time, keeps: keeps, tail: tail)
        if motion.blur.running { out.blur = max(0, blur) }
        out.pathFrame = motion.path.aim(s.pathData, fits: s.contentMode != "original", in: out.frame.size, dress, at: time, keeps: keeps, tail: tail)
        if !s.borderSides.isNull || !motion.sides.target.isEmpty {
            let sides = Insets(borderSides: s.borderSides).borderRects(in: look.frame.size)
            let morphs = LoomPathMorph.start(from: motion.sides.target, to: sides, commands: \.count) != nil
            let moved = motion.sides.aim(sides, morphs ? dress : nil, at: time, keeps: keeps && morphs, tail: tail)
            if motion.sides.running { out.sides = moved }
        }
        out.shadow = motion.shadow.aim(look.shadow, dress, fading: recolor, at: time, keeps: keeps, tail: tail)
        if e.kind == .svg || !s.pathData.isEmpty {
            let trim = motion.stroke.aim(StrokeTrim(s.stroke), dress, at: time, keeps: keeps, tail: tail)
            if motion.stroke.running { out.pathStroke = trim }
        }
        let dressing = motion.dressing
        motion.kept = dressing ? nil : (rest, KeptLook(out))
        return present(motion, out, running: moves || dressing)
    }
}
