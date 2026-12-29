import Foundation
import LoomCoreAnimation

public struct LoomContentPose: Hashable {
    public static let rest = LoomContentPose()

    public var offset: Double
    public var scale: Double
    public var opacity: Double

    public init(offset: Double = 0, scale: Double = 1, opacity: Double = 1) {
        self.offset = offset
        self.scale = scale
        self.opacity = opacity
    }

    public func mixed(_ other: LoomContentPose, _ progress: Double) -> LoomContentPose {
        LoomContentPose(offset: offset + (other.offset - offset) * progress,
                        scale: scale + (other.scale - scale) * progress,
                        opacity: opacity + (other.opacity - opacity) * progress)
    }
}

public struct LoomContentTransition: Hashable {
    public enum Picture { case none, plain, hosted }

    public let move: LoomSwapMove
    public let duration: Double
    public let easesOut: Bool

    init(_ move: LoomSwapMove, _ duration: Double, easesOut: Bool = true) {
        self.move = move
        self.duration = duration
        self.easesOut = easesOut
    }

    public static func text(_ name: String, from old: String, to new: String, reducesMotion: Bool) -> LoomContentTransition? {
        guard !name.isEmpty, old != new else { return nil }
        switch name {
        case "pushNumeric":
            guard !reducesMotion, let from = number(old), let to = number(new), from != to else { return nil }
            return LoomContentTransition(.push(from: to > from ? .bottom : .top), 0.2)
        case "stream": return reducesMotion ? nil : LoomContentTransition(.fade, 0.14)
        case "push", "pushDown": return LoomContentTransition(.push(from: .bottom), 0.22)
        case "pushUp": return LoomContentTransition(.push(from: .top), 0.22)
        default: return LoomContentTransition(.fade, 0.22)
        }
    }

    public static func image(_ seconds: Double, from old: Picture, to new: Picture, hosted: Bool) -> LoomContentTransition? {
        guard seconds > 0 else { return nil }
        switch (old, new) {
        case (.none, .plain): return LoomContentTransition(.fade, seconds)
        case (.plain, .plain), (.plain, .none): return LoomContentTransition(.fade, seconds, easesOut: false)
        case (.hosted, .hosted) where hosted: return LoomContentTransition(.fade, seconds, easesOut: false)
        default: return nil
        }
    }

    public static func container(_ name: String, animation: Double, rightToLeft: Bool) -> LoomContentTransition {
        let seconds = animation > 0 ? animation : 0.18
        switch name {
        case "pushFromLeft": return LoomContentTransition(.push(from: rightToLeft ? .right : .left), seconds)
        case "pushFromRight": return LoomContentTransition(.push(from: rightToLeft ? .left : .right), seconds)
        case "moveInFromTop": return LoomContentTransition(.moveIn(from: .bottom), seconds)
        case "flipOrFade": return LoomContentTransition(.fade, 0.2)
        default: return LoomContentTransition(.fade, seconds, easesOut: name != "fadeWithDefaultTiming")
        }
    }

    public func progress(at elapsed: Double) -> Double {
        LoomAnimationTiming(kind: .timing(easesOut ? "easeOut" : "linear"), duration: duration, delay: 0).progress(at: elapsed)
    }

    public static func origin(leaving old: CGRect, for new: CGRect) -> CGPoint {
        let near = abs(old.minX - new.minX) <= max(old.width, new.width) && abs(old.minY - new.minY) <= max(old.height, new.height)
        return near ? old.origin : new.origin
    }

    private static func number(_ string: String) -> Double? {
        let text = string.trimmingCharacters(in: .whitespacesAndNewlines)
        var value = 0.0, found = false
        for scalar in text.unicodeScalars where scalar.properties.numericType == .decimal {
            value = value * 10 + (scalar.properties.numericValue ?? 0)
            found = true
        }
        guard found else { return nil }
        let sign = text.unicodeScalars.first { $0.properties.generalCategory != .format }
        return sign == "-" || sign == "\u{2212}" ? -value : value
    }
}

public struct LoomContentSwap<Content> {
    public let old: Content
    public let transition: LoomContentTransition
    private let start: Double

    public init(from old: Content, _ transition: LoomContentTransition, at time: Double) {
        self.old = old
        self.transition = transition
        start = time
    }

    public func isRunning(at time: Double) -> Bool { time < start + transition.duration }

    public func progress(at time: Double) -> Double { transition.progress(at: time - start) }
}

public struct LoomSourceImageChange {
    public let fade: Double
    public let clearsWhilePending: Bool

    public init(crossfade: Double?, hasPicture: @autoclosure () -> Bool, sameContent: Bool, sameName: Bool, waitingFade: Double = 0) {
        let fade = crossfade.map { sameName ? waitingFade : sameContent && waitingFade == 0 ? 0 : $0 } ?? 0
        self.fade = fade != 0 && hasPicture() ? fade : 0
        clearsWhilePending = !sameContent && self.fade == 0
    }

    public var transition: LoomContentTransition? { fade > 0 ? LoomContentTransition(.fade, fade, easesOut: false) : nil }
}

public extension Document {
    var contentTransitionNodes: [Bool] {
        guard uses(.contentTransition, .counter, .crossfade) else { return [] }
        return memoized("contentTransitionNodes") {
            let found = branchFlags.map { $0 & 4 != 0 }
            return found.contains(true) ? found : []
        }
    }

    var containerTransitionNodes: [Bool] {
        guard uses(.contentTransition) else { return [] }
        return memoized("containerTransitionNodes") {
            let found = branchFlags.map { $0 & 8 != 0 }
            return found.contains(true) ? found : []
        }
    }
}
