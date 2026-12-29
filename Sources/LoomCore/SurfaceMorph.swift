import CLoomBridge
import Foundation

extension LoomMenuMotionPoint {
    var point: CGPoint { CGPoint(x: x, y: y) }
}

extension LoomMenuMotionSize {
    var size: CGSize { CGSize(width: width, height: height) }
}

extension LoomMenuMotionRect {
    var rect: CGRect { CGRect(origin: origin.point, size: size.size) }
}

extension CGPoint {
    var surfacePoint: LoomMenuMotionPoint { LoomMenuMotionPoint(x: x, y: y) }
}

extension CGSize {
    var surfaceSize: LoomMenuMotionSize { LoomMenuMotionSize(width: width, height: height) }
}

extension CGRect {
    var surfaceRect: LoomMenuMotionRect { LoomMenuMotionRect(origin: origin.surfacePoint, size: size.surfaceSize) }
}

public struct LoomDampedSpring: Equatable, Sendable {
    public var dampingRatio: Double
    public var response: Double

    public init(_ dampingRatio: Double, _ response: Double) { (self.dampingRatio, self.response) = (dampingRatio, response) }
    init(_ value: LoomMenuMotionSpring) { self.init(value.dampingRatio, value.response) }
    var raw: LoomMenuMotionSpring { LoomMenuMotionSpring(dampingRatio: dampingRatio, response: response) }
    public func timeScaled(_ factor: Double) -> LoomDampedSpring { LoomDampedSpring(loom_surface_scaled(raw, factor)) }
    public func advance(_ value: inout Double, velocity: inout Double, toward target: Double, by time: Double) {
        let state = loom_surface_spring_step(LoomMenuMotionValue(value: value, velocity: velocity, target: target, spring: raw), time)
        (value, velocity) = (state.value, state.velocity)
    }
    public func unitStep(at time: Double) -> Double { loom_surface_spring_unit(raw, time) }
}

public struct LoomMorphKick: Equatable, Sendable {
    public var delay: Double
    public var amplitude: Double
    public var duration: Double
    public var kick: LoomDampedSpring
    public var settle: LoomDampedSpring

    public init(delay: Double, amplitude: Double, duration: Double, kick: LoomDampedSpring, settle: LoomDampedSpring) {
        (self.delay, self.amplitude, self.duration, self.kick, self.settle) = (delay, amplitude, duration, kick, settle)
    }

    init(_ v: LoomMenuMotionKick) {
        self.init(delay: v.delay, amplitude: v.amplitude, duration: v.duration, kick: LoomDampedSpring(v.kick), settle: LoomDampedSpring(v.settle))
    }
    var raw: LoomMenuMotionKick { LoomMenuMotionKick(delay: delay, amplitude: amplitude, duration: duration, kick: kick.raw, settle: settle.raw) }
    public func offset(at time: Double, speed: Double) -> Double { loom_surface_kick(raw, time, speed) }
}

public struct LoomMorphSettings: Equatable, Sendable {
    var raw: LoomMenuMotionMorphSettings

    public init() { raw = loom_surface_morph_settings() }
    init(_ value: LoomMenuMotionMorphSettings) { raw = value }
    public var speed: Double { get { raw.speed } set { raw.speed = newValue } }
    public var mainEjectSpring: LoomDampedSpring { get { LoomDampedSpring(raw.mainEjectSpring) } set { raw.mainEjectSpring = newValue.raw } }
    public var mainAbsorbSpring: LoomDampedSpring { get { LoomDampedSpring(raw.mainAbsorbSpring) } set { raw.mainAbsorbSpring = newValue.raw } }
    public var startingShapeRatio: Double { get { raw.startingShapeRatio } set { raw.startingShapeRatio = newValue } }
    public var growingIntermediateShapeRatio: Double { get { raw.growingIntermediateShapeRatio } set { raw.growingIntermediateShapeRatio = newValue } }
    public var cornerRadiusDelay: Double { get { raw.cornerRadiusDelay } set { raw.cornerRadiusDelay = newValue } }
    public var cornerRadiusSpring: LoomDampedSpring { get { LoomDampedSpring(raw.cornerRadiusSpring) } set { raw.cornerRadiusSpring = newValue.raw } }
    public var cornerRadiusReach: Double { get { raw.cornerRadiusReach } set { raw.cornerRadiusReach = newValue } }
    public var cornerRadiusReopenDelay: Double { get { raw.cornerRadiusReopenDelay } set { raw.cornerRadiusReopenDelay = newValue } }
    public var cornerRadiusRestartSpring: LoomDampedSpring { get { LoomDampedSpring(raw.cornerRadiusRestartSpring) } set { raw.cornerRadiusRestartSpring = newValue.raw } }
    public var gaussianRadius: Double { get { raw.gaussianRadius } set { raw.gaussianRadius = newValue } }
    public var smoothOnSpring: LoomDampedSpring { get { LoomDampedSpring(raw.smoothOnSpring) } set { raw.smoothOnSpring = newValue.raw } }
    public var smoothOffSpring: LoomDampedSpring { get { LoomDampedSpring(raw.smoothOffSpring) } set { raw.smoothOffSpring = newValue.raw } }
    public var smoothOffDelayEject: Double { get { raw.smoothOffDelayEject } set { raw.smoothOffDelayEject = newValue } }
    public var smoothOffDelayAbsorb: Double { get { raw.smoothOffDelayAbsorb } set { raw.smoothOffDelayAbsorb = newValue } }
    public var contentBlurRadius: Double { get { raw.contentBlurRadius } set { raw.contentBlurRadius = newValue } }
    public var contentFadeSpring: LoomDampedSpring { get { LoomDampedSpring(raw.contentFadeSpring) } set { raw.contentFadeSpring = newValue.raw } }
    public var dismissFadeSpring: LoomDampedSpring { get { LoomDampedSpring(raw.dismissFadeSpring) } set { raw.dismissFadeSpring = newValue.raw } }
    public var blurOutMinScale: Double { get { raw.blurOutMinScale } set { raw.blurOutMinScale = newValue } }
    public var blurOutMaxScale: Double { get { raw.blurOutMaxScale } set { raw.blurOutMaxScale = newValue } }
    public var blurOutScaleFromHeight: Double { get { raw.blurOutScaleFromHeight } set { raw.blurOutScaleFromHeight = newValue } }
    public var blurOutScaleHeightSpan: Double { get { raw.blurOutScaleHeightSpan } set { raw.blurOutScaleHeightSpan = newValue } }
    public var lensBlurRadius: Double { get { raw.lensBlurRadius } set { raw.lensBlurRadius = newValue } }
    public var blurOutSpring: LoomDampedSpring { get { LoomDampedSpring(raw.blurOutSpring) } set { raw.blurOutSpring = newValue.raw } }
    public var blurInSpring: LoomDampedSpring { get { LoomDampedSpring(raw.blurInSpring) } set { raw.blurInSpring = newValue.raw } }
    public var blurInDelayEject: Double { get { raw.blurInDelayEject } set { raw.blurInDelayEject = newValue } }
    public var blurInDelayAbsorb: Double { get { raw.blurInDelayAbsorb } set { raw.blurInDelayAbsorb = newValue } }
    public var lensDisplacement: Double { get { raw.lensDisplacement } set { raw.lensDisplacement = newValue } }
    public var lensDisplacementSide: Double { get { raw.lensDisplacementSide } set { raw.lensDisplacementSide = newValue } }
    public var lensOnSpringEject: LoomDampedSpring { get { LoomDampedSpring(raw.lensOnSpringEject) } set { raw.lensOnSpringEject = newValue.raw } }
    public var lensOnSpringAbsorb: LoomDampedSpring { get { LoomDampedSpring(raw.lensOnSpringAbsorb) } set { raw.lensOnSpringAbsorb = newValue.raw } }
    public var lensOnDelayEject: Double { get { raw.lensOnDelayEject } set { raw.lensOnDelayEject = newValue } }
    public var lensOffSpringEject: LoomDampedSpring { get { LoomDampedSpring(raw.lensOffSpringEject) } set { raw.lensOffSpringEject = newValue.raw } }
    public var lensOffSpringAbsorb: LoomDampedSpring { get { LoomDampedSpring(raw.lensOffSpringAbsorb) } set { raw.lensOffSpringAbsorb = newValue.raw } }
    public var lensOffDelayEject: Double { get { raw.lensOffDelayEject } set { raw.lensOffDelayEject = newValue } }
    public var lensOffDelayAbsorb: Double { get { raw.lensOffDelayAbsorb } set { raw.lensOffDelayAbsorb = newValue } }
    public var kickEjectee: LoomMorphKick { get { LoomMorphKick(raw.kickEjectee) } set { raw.kickEjectee = newValue.raw } }
    public var kickAbsorbee: LoomMorphKick { get { LoomMorphKick(raw.kickAbsorbee) } set { raw.kickAbsorbee = newValue.raw } }
    public var kickSource: LoomMorphKick { get { LoomMorphKick(raw.kickSource) } set { raw.kickSource = newValue.raw } }
    public var kickCarrySpring: LoomDampedSpring { get { LoomDampedSpring(raw.kickCarrySpring) } set { raw.kickCarrySpring = newValue.raw } }
    public var sourceKickCarrySpring: LoomDampedSpring { get { LoomDampedSpring(raw.sourceKickCarrySpring) } set { raw.sourceKickCarrySpring = newValue.raw } }
    public var kickFullHeight: Double { get { raw.kickFullHeight } set { raw.kickFullHeight = newValue } }
    public var kickMinimumHeight: Double { get { raw.kickMinimumHeight } set { raw.kickMinimumHeight = newValue } }
    public func kickShare(height: Double) -> Double { loom_surface_kick_share(raw, height) }
    public static func == (a: Self, b: Self) -> Bool { loom_surface_morph_settings_equal(a.raw, b.raw) }
}

public struct LoomMorphShape: Equatable, Sendable {
    public var center: CGPoint
    public var size: CGSize
    public var radius: Double
    public var scale: Double

    init(_ v: LoomMenuMotionShape) { (center, size, radius, scale) = (v.center.point, v.size.size, v.radius, v.scale) }
    var raw: LoomMenuMotionShape { LoomMenuMotionShape(center: center.surfacePoint, size: size.surfaceSize, radius: radius, scale: scale) }
    public var rect: CGRect { loom_surface_shape_rect(raw).rect }
}

public struct LoomMorphFrame: Equatable, Sendable {
    public var progress: Double
    public var shape: LoomMorphShape
    public var source: LoomMorphShape
    public var kick: Double
    public var sourceKick: Double
    public var outlineBlur: Double
    public var lensScale: Double
    public var lensBlur: Double
    public var lensDepth: Double
    public var presence: Double
    public var retention = 1.0
    public var elevation = 1.0

    init(_ v: LoomMenuMotionMorphFrame) {
        (progress, shape, source) = (v.progress, LoomMorphShape(v.shape), LoomMorphShape(v.source))
        (kick, sourceKick, outlineBlur) = (v.kick, v.sourceKick, v.outlineBlur)
        (lensScale, lensBlur, lensDepth) = (v.lensScale, v.lensBlur, v.lensDepth)
        (presence, retention, elevation) = (v.presence, v.retention, v.elevation)
    }

    public var shapeContentOpacity: Double { loom_surface_opacity(progress) }
    public var sourceContentOpacity: Double { loom_surface_opacity(1 - progress) }
    public var overlayOpacity: Double { loom_surface_opacity(presence) * loom_surface_opacity(retention) }
    public var inPlaceOpacity: Double { loom_surface_opacity(1 - presence) }
    public func contentCenter(in shape: LoomMorphShape, height: Double) -> CGPoint { loom_surface_shape_content(shape.raw, height, lensScale).point }
}

public struct LoomMorph: Sendable {
    var raw: LoomMenuMotionMorph
    public var settings: LoomMorphSettings { get { LoomMorphSettings(raw.settings) } set { raw.settings = newValue.raw } }
    public var source: CGRect { get { raw.source.rect } set { raw.source = newValue.surfaceRect } }
    public var destination: CGRect { get { raw.destination.rect } set { raw.destination = newValue.surfaceRect } }
    public var destinationRadius: Double { get { raw.destinationRadius } set { raw.destinationRadius = newValue } }
    public var isPresented: Bool { raw.presented }
    public var time: Double { raw.time }
    public var isAtRest: Bool { loom_surface_morph_rest(raw) }
    public var frame: LoomMorphFrame { LoomMorphFrame(loom_surface_morph_frame(raw)) }

    init(_ v: LoomMenuMotionMorph) { raw = v }
    public init(source: CGRect, destination: CGRect, destinationRadius: Double, settings: LoomMorphSettings = LoomMorphSettings(), presented: Bool = false) {
        raw = loom_surface_morph(source.surfaceRect, destination.surfaceRect, destinationRadius, settings.raw, presented)
    }

    public mutating func setPresented(_ presented: Bool) { raw = loom_surface_morph_present(raw, presented) }
    public mutating func advance(by delta: Double) { raw = loom_surface_morph_advance(raw, delta) }
}
