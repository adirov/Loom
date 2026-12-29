import Foundation
import CLoomBridge
import LoomGeometry

public struct LoomRowMotionPlan {
    public var slides, resizes, follows: Bool
    public var fadeIn, fadeOut, clips: Set<AnyHashable>
    public var enterOffset: [AnyHashable: CGFloat]
    public var anchor: AnyHashable?

    public init(slides: Bool = false, resizes: Bool = false, fadeIn: Set<AnyHashable> = [], fadeOut: Set<AnyHashable> = [], enterOffset: [AnyHashable: CGFloat] = [:], follows: Bool = false, anchor: AnyHashable? = nil, clips: Set<AnyHashable> = []) {
        (self.slides, self.resizes, self.follows) = (slides, resizes, follows)
        (self.fadeIn, self.fadeOut, self.clips) = (fadeIn, fadeOut, clips)
        self.enterOffset = enterOffset
        self.anchor = anchor
    }

    public mutating func merge(_ other: LoomRowMotionPlan) {
        slides = slides || other.slides
        follows = follows || other.follows
        anchor = anchor ?? other.anchor
        resizes = resizes || other.resizes
        fadeIn.formUnion(other.fadeIn)
        fadeOut.formUnion(other.fadeOut)
        enterOffset.merge(other.enterOffset) { _, new in new }
        clips.formUnion(other.clips)
    }

    public var isEmpty: Bool { !slides && !resizes && fadeIn.isEmpty && fadeOut.isEmpty && enterOffset.isEmpty }

    package var transition: Int { (slides ? 1 : 0) | (resizes ? 2 : 0) }
}

public struct LoomRowMotionPolicy {
    public let duration: Double
    public let curveName: String
    public let resizeTolerance: CGFloat
    public let entryDirectives: [Int]
    public let clippingDirectives: [Bool]

    public init(document: Document?) {
        duration = document?.meta["duration"]?.asDouble ?? 0.2
        curveName = Self.curveName(document?.meta["curve"]?.asString ?? "easeOut")
        resizeTolerance = CGFloat(document?.meta["resizeTolerance"]?.asDouble ?? 0.5)
        let entry = document?.state.first { $0.name == "entryDirectives" }?.initial.asList?.compactMap(\.asInt) ?? []
        entryDirectives = entry.count == 128 ? entry : [Int](repeating: 0, count: 128)
        let clipping = document?.state.first { $0.name == "clippingDirectives" }?.initial.asList?.map(\.isTruthy) ?? []
        clippingDirectives = clipping.count == 32 ? clipping : [Bool](repeating: false, count: 32)
    }

    private static func curveName(_ name: String) -> String {
        if name == "easeInOut" { return "easeInEaseOut" }
        return ["linear", "easeIn", "easeOut", "easeInEaseOut"].contains(name) ? name : "default"
    }

    private var travel = 0.0, last = LoomParsedCurve()
    public var slideCurve: String?
    package var preset: String { slideCurve ?? (curveName == "easeInEaseOut" ? "easeInOut" : curveName) }

    public mutating func resize(_ motion: Value, by delta: Double, remaining: Double) -> Value {
        guard delta != 0, case var .record(plan) = motion, let name = plan["curve"]?.asString else { return motion }
        last = loom_curve_continue(last, travel, remaining, delta + remaining)
        travel = delta + remaining
        if last.kind == 0 { last = loom_curve_name(name, name.utf8.count, true) }
        else { plan["curve"] = .string("cubic-bezier(\(last.a),\(last.b),\(last.c),\(last.d))") }
        slideCurve = plan["curve"]?.asString
        return .record(plan)
    }

    package func entry(of id: AnyHashable, in plan: LoomRowMotionPlan, captured: Bool, hosted: Bool) -> LoomRowEntry {
        let fadesIn = plan.fadeIn.contains(id)
        let facts = plan.transition | (captured ? 4 : 0) | (plan.enterOffset[id] != nil ? 8 : 0) | (hosted ? 16 : 0)
            | (fadesIn ? 32 : 0) | (fadesIn && plan.fadeOut.contains(id) ? 64 : 0)
        return LoomRowEntry(rawValue: entryDirectives[facts])
    }

    package func clips(_ id: AnyHashable, in plan: LoomRowMotionPlan, wasClipping: Bool, hosted: Bool) -> Bool {
        clippingDirectives[3 | (hosted ? 4 : 0) | (wasClipping ? 8 : 0) | (plan.clips.contains(id) ? 16 : 0)]
    }

    package func reshapes(_ old: CGRect, to new: CGRect) -> Bool {
        abs(old.height - new.height) > resizeTolerance || abs(old.width - new.width) > resizeTolerance
    }

    package func step(of id: AnyHashable, in plan: LoomRowMotionPlan, captured: LoomRowCapture?, target: CGRect, hosted: Bool, down: CGFloat) -> LoomRowStep {
        let entry = entry(of: id, in: plan, captured: captured != nil, hosted: hosted)
        let start = entry.start(captured: captured?.frame, target: target, offset: plan.enterOffset[id], down: down)
        guard let captured else { return LoomRowStep(entry: entry, start: start, clipsFrom: nil, holdsParts: false) }
        let old = captured.frame, clips = plan.resizes && abs(old.height - target.height) > resizeTolerance && clips(id, in: plan, wasClipping: captured.wasClipping, hosted: hosted)
        let holds = LoomRowMotionRuntimePlan.shouldHoldInner(reshaped: reshapes(old, to: target), entering: entry.contains(.enters), hasInner: !captured.inner.isEmpty)
        return LoomRowStep(entry: entry, start: start, clipsFrom: clips ? old.height : nil, holdsParts: start != nil && holds)
    }
}

package struct LoomRowStep {
    package let entry: LoomRowEntry
    package let start: CGRect?
    package let clipsFrom: CGFloat?
    package let holdsParts: Bool
}

package struct LoomRowEntry: OptionSet {
    package let rawValue: Int

    package init(rawValue: Int) { self.rawValue = rawValue }

    package static let stays = LoomRowEntry(rawValue: 1), enters = LoomRowEntry(rawValue: 2), fades = LoomRowEntry(rawValue: 4)

    package func start(captured: CGRect?, target: CGRect, offset: CGFloat?, down: CGFloat) -> CGRect? {
        if contains(.stays) { return captured }
        guard contains(.enters), let offset else { return nil }
        return target.offsetBy(dx: 0, dy: offset * down)
    }

    package func nativeStart(of native: AnyObject, in captured: LoomRowCapture?) -> CGRect? {
        contains(.stays) && !contains(.enters) ? captured?.nativeFrames[ObjectIdentifier(native)] : nil
    }
}

package struct LoomRowKeepMargin {
    private var current: (original: CGFloat, raised: CGFloat)?
    private var generation = 0

    package init() {}

    package mutating func raise(_ keep: CGFloat, to height: CGFloat) -> CGFloat? {
        generation &+= 1
        guard keep < height else { return nil }
        let original = current.flatMap { $0.raised == keep ? $0.original : nil } ?? keep
        current = (original, height)
        return height
    }

    package mutating func scheduleRestore() -> Int? {
        guard current != nil else { return nil }
        generation &+= 1
        return generation
    }

    package mutating func finish(_ restore: Int, keep: CGFloat?) -> CGFloat? {
        guard restore == generation, let current else { return nil }
        self.current = nil
        return keep == current.raised ? current.original : nil
    }
}
