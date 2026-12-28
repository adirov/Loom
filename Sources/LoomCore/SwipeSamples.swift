import Foundation

public struct LoomSwipeSamples {
    static let window: TimeInterval = 0.1
    private static let reportShape = LoomShape.of(sorted: ["phase", "progress", "translation", "velocity"])

    private var samples: [(time: TimeInterval, translation: CGFloat)] = []

    public init() {}

    init?(_ value: Value) {
        guard case let .list(items) = value, items.count % 2 == 0 else { return nil }
        for at in stride(from: 0, to: items.count, by: 2) {
            guard let time = items[at].asDouble, let translation = items[at + 1].asDouble else { return nil }
            samples.append((time, CGFloat(translation)))
        }
    }

    var value: Value { .list(samples.flatMap { [.double($0.time), .double(Double($0.translation))] }) }

    package var count: Int { samples.count }
    public var translation: CGFloat { samples.last?.translation ?? 0 }

    public var lastInterval: TimeInterval? {
        samples.count >= 2 ? samples[samples.count - 1].time - samples[samples.count - 2].time : nil
    }

    public mutating func add(_ translation: CGFloat, at time: TimeInterval) {
        samples.append((time, translation))
        samples.removeAll { time - $0.time > Self.window }
    }

    public func velocity(at time: TimeInterval) -> CGFloat {
        guard let first = samples.first, let last = samples.last, time - last.time <= Self.window else { return 0 }
        let elapsed = last.time - first.time
        guard elapsed > 0.008 else { return 0 }
        return (last.translation - first.translation) / CGFloat(elapsed)
    }

    public static func report(phase: String, translation: CGFloat, velocity: CGFloat, width: CGFloat, rightToLeft: Bool) -> Value {
        let sign: CGFloat = rightToLeft ? -1 : 1
        let progress = width > 0 ? min(1, max(-1, translation * sign / width)) : 0
        return report([
            .string(phase),
            .double(Double(progress)),
            .double(Double(translation * sign)),
            .double(Double(velocity * sign)),
        ])
    }

    static func report(_ values: [Value]) -> Value { .record(LoomRecord(shape: reportShape, values: values)) }
}

package final class LoomSwipeDragSession {
    package typealias Perform = (Int32, Element, [Value]) -> Void
    private let width: CGFloat
    private let element: () -> Element?
    private var samples = LoomSwipeSamples()

    package init(width: CGFloat, samples: LoomSwipeSamples = LoomSwipeSamples(), element: @escaping () -> Element?) {
        self.width = width
        self.samples = samples
        self.element = element
    }

    package func begin(at time: TimeInterval, perform: Perform) {
        samples.add(0, at: time)
        emit("began", 0, 0, perform)
    }

    package func move(_ distance: CGFloat, relative: Bool = false, velocity: CGFloat? = nil, at time: TimeInterval, perform: Perform) {
        samples.add(relative ? samples.translation + distance : distance, at: time)
        emit("changed", samples.translation, velocity ?? samples.velocity(at: time), perform)
    }

    package func finish(translation: CGFloat? = nil, velocity: CGFloat? = nil, cancelled: Bool, at time: TimeInterval, perform: Perform) {
        emit(cancelled ? "cancelled" : "ended", translation ?? samples.translation, velocity ?? samples.velocity(at: time), perform)
    }

    private func emit(_ phase: String, _ translation: CGFloat, _ velocity: CGFloat, _ perform: Perform) {
        guard let e = element(), let action = e.style.onReveal else { return }
        let report = LoomSwipeSamples.report(phase: phase, translation: translation, velocity: velocity, width: width, rightToLeft: e.rightToLeft)
        perform(action, e, [report])
    }
}
