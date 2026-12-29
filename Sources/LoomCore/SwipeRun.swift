import Foundation
import LoomGeometry

public struct LoomSwipeRun {
    public enum Resume: Equatable {
        case refused
        case ended
        case continues
    }

    public struct Rest {
        public let motion: LoomSwipeMotion
        public let time: Double

        public init(motion: LoomSwipeMotion, time: Double) {
            (self.motion, self.time) = (motion, time)
        }
    }

    public static let frameRate = 120.0
    public static let fillHold = 0.3
    public static let updateTimeout = 0.5
    static let fillOverhang = 74.0

    public let direction: CGFloat
    public private(set) var motion: LoomSwipeMotion
    public private(set) var time: Double
    public private(set) var awaitsUpdate: Bool
    public var samples: LoomSwipeSamples
    public var rest: Rest?

    public init(direction: CGFloat, time: Double) {
        self.init(direction: direction, time: time, motion: LoomSwipeMotion(), awaitsUpdate: false, samples: LoomSwipeSamples())
    }

    init(direction: CGFloat, time: Double, motion: LoomSwipeMotion, awaitsUpdate: Bool, samples: LoomSwipeSamples) {
        self.direction = direction > 0 ? 1 : -1
        self.time = time
        (self.motion, self.awaitsUpdate, self.samples) = (motion, awaitsUpdate, samples)
    }

    public var isFilling: Bool { motion.state == .filling }

    public var idleDelay: Double {
        min(1 / 30, max(1.5 / Self.frameRate, 1.5 * (samples.lastInterval ?? 1 / 60)))
    }

    public mutating func configure(_ parameters: LoomSwipeParameters, animated: Bool) {
        motion.configure(parameters)
        let state = motion.state
        guard state == .open || state == .settling(open: true) else { return }
        motion.settle(to: parameters.openDistance, velocity: motion.body.velocity, animated: animated)
    }

    public mutating func catchUp(to now: Double) {
        var reached = time
        if let rest, now >= rest.time {
            motion = rest.motion
            reached = rest.time
        }
        while now - reached > 0.000001, !motion.isAtRest {
            let step = min(1 / Self.frameRate, now - reached)
            motion.advance(by: step)
            reached += step
        }
        time = now
        rest = nil
    }

    public mutating func resume(toward direction: CGFloat, at now: Double) -> Resume {
        guard !isFilling, !awaitsUpdate else { return .refused }
        catchUp(to: now)
        let moves = abs(motion.body.value) >= 0.1 || abs(motion.body.velocity) >= 5
        return moves || (direction > 0) == (self.direction > 0) ? .continues : .ended
    }

    public mutating func begin() {
        motion.begin()
        samples = LoomSwipeSamples()
    }

    public mutating func drag(to translation: CGFloat, velocity: CGFloat? = nil, sampledAt sampled: Double, now: Double, reduceMotion: Bool) -> Bool {
        catchUp(to: now)
        samples.add(translation, at: sampled)
        let speed = velocity ?? samples.velocity(at: sampled), wasArmed = motion.isArmed
        motion.change(translation: Double(translation * direction), velocity: Double(speed * direction), distanceFromCommitEdge: .greatestFiniteMagnitude, reduceMotion: reduceMotion)
        return wasArmed != motion.isArmed
    }

    public mutating func lift(at translation: CGFloat, velocity: CGFloat? = nil, sampledAt sampled: Double, now: Double, cancelled: Bool, animated: Bool) -> Bool {
        catchUp(to: now)
        let speed = velocity ?? samples.velocity(at: sampled)
        samples = LoomSwipeSamples()
        return motion.end(translation: Double(translation * direction), velocity: Double(speed * direction), cancelled: cancelled, animated: animated)
    }

    public mutating func close(at now: Double, animated: Bool) {
        catchUp(to: now)
        awaitsUpdate = false
        motion.settle(to: 0, velocity: isFilling ? 0 : motion.body.velocity, animated: animated)
    }

    public mutating func fill(_ width: CGFloat, at now: Double, animated: Bool) {
        catchUp(to: now)
        motion.settle(to: Double(width) + Self.fillOverhang, velocity: motion.body.velocity, animated: animated, filling: true)
    }

    public mutating func awaitUpdate() { awaitsUpdate = true }
}

public protocol LoomSwipeOptionItem {
    var group: String { get }
    var destructive: Bool { get }
    var fill: Bool { get }
    var closeOnUpdate: Bool { get }
}

public extension Element {
    var swipeFields: LoomRecord? {
        guard !style.disabled, style.onReveal != nil, case let .record(fields) = style.reveal else { return nil }
        return fields
    }
}

open class LoomRowSwipe<Option: LoomSwipeOptionItem & Equatable> {
    public enum Delivery: Equatable {
        case fill, update, close
    }
    public enum Update: Equatable {
        case keep, ended, close
        case replace(close: Bool)
    }
    public weak var element: Element?
    public let id: String
    public let rowSize: CGSize
    public var layout: LoomSwipeLayout
    public var lists: LoomSwipeOptionLists
    public private(set) var options: [Option]
    public var run: LoomSwipeRun
    public var pressed: Int?
    public private(set) var delivered = false
    public private(set) var delivering = false
    public var tracking = false
    public var refills = false
    public var completion: (() -> Void)?

    public init(element: Element, rowSize: CGSize, options: [Option], layout: LoomSwipeLayout, lists: LoomSwipeOptionLists, direction: CGFloat, time: Double) {
        self.element = element
        id = element.style.id
        self.rowSize = rowSize
        self.options = options
        self.layout = layout
        self.lists = lists
        run = LoomSwipeRun(direction: direction, time: time)
    }

    public var direction: CGFloat { run.direction }
    public var motion: LoomSwipeMotion { run.motion }
    public var time: Double { run.time }
    public var rest: LoomSwipeRun.Rest? { run.rest }
    public var primary: Option? { direction > 0 ? options.first : options.last }
    public func configure(animated: Bool) { run.configure(layout.parameters(isDestructive: primary?.destructive ?? false), animated: animated) }
    public func catchUp(to now: Double) { run.catchUp(to: now) }
    public func begin() {
        run.begin()
        pressed = nil
        delivered = false
        tracking = true
    }
    public func resume(toward direction: CGFloat, at now: Double) -> LoomSwipeRun.Resume {
        delivering ? .refused : run.resume(toward: direction, at: now)
    }
    public func close(at now: Double, animated: Bool) {
        tracking = false
        completion = nil
        pressed = nil
        run.close(at: now, animated: animated)
    }
    public func deliver(_ option: Option, busy: Bool = false) -> Delivery? {
        guard !delivered, !run.awaitsUpdate, !run.isFilling, !busy, let e = element, e.style.onReveal != nil else { return nil }
        delivered = true
        delivering = true
        if option.fill {
            refills = false
            tracking = false
            return .fill
        }
        if option.closeOnUpdate {
            run.awaitUpdate()
            return .update
        }
        return .close
    }
    package func take(_ swipe: LoomRustSwipe) {
        (run, pressed, delivered, tracking) = (swipe.run, swipe.pressed, swipe.delivered, swipe.tracking)
        refills = run.isFilling && swipe.deadline != nil
    }
    public func finishDelivery() { delivering = false }
    public func closeAfterUpdate(active: Bool) -> Bool { active && run.awaitsUpdate }
    public func update(lists: LoomSwipeOptionLists, at now: @autoclosure () -> Double, rightToLeft: Bool, active: Bool, convert: (LoomSwipeOptionFields) -> Option) -> Update {
        guard self.lists != lists else { return .keep }
        let updated = lists.options(direction: direction, rightToLeft: rightToLeft).map(convert)
        guard options.map({ $0.group }) == updated.map({ $0.group }), options.map({ $0.destructive }) == updated.map({ $0.destructive }) else { return .ended }
        self.lists = lists
        guard updated != options else { return active && run.awaitsUpdate ? .close : .keep }
        run.catchUp(to: now())
        options = updated
        pressed = nil
        return .replace(close: active && run.awaitsUpdate)
    }
}

public extension LoomSwipeLayout {
    var drawingOrder: [Int] { direction > 0 ? buttons.indices.reversed() : Array(buttons.indices) }

    func button(at point: CGPoint, shown: (Int) -> (frame: CGRect, opacity: CGFloat, scale: CGFloat)) -> Int? {
        drawingOrder.last {
            let button = shown($0)
            return button.opacity > 0.1 && button.scale > 0.3 && button.frame.contains(point)
        }
    }

    func button(at point: CGPoint, in motion: LoomSwipeMotion) -> Int? {
        let header = header(motion)
        guard header.strip.contains(point) else { return nil }
        return button(at: CGPoint(x: point.x - header.strip.minX, y: point.y)) {
            let frame = buttonFrame(motion, $0, distance: header.distance)
            return (frame.slot, frame.opacity, frame.scale)
        }
    }
}
