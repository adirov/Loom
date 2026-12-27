import CLoomBridge
import Foundation

private struct Change {
    let layer: LoomAnimationLayer
    let completion: ((Bool) -> Void)?
    let isAnimated: Bool
    let start: Int
}

private extension [UInt64] {
    mutating func append(_ numbers: (Double, Double, Double, Double)) {
        append(numbers.0.bitPattern)
        append(numbers.1.bitPattern)
        append(numbers.2.bitPattern)
        append(numbers.3.bitPattern)
    }

    mutating func append(_ timing: LoomAnimationTiming) {
        let head: UInt64, parameters: (Double, Double, Double, Double)
        switch timing.kind {
        case let .timing(name):
            head = name == "linear" ? 0 : name == "easeIn" ? 1 << 16 : name == "easeOut" ? 2 << 16 : name == "easeInOut" ? 3 << 16 : 4 << 16
            parameters = (0, 0, 0, 0)
        case let .spring(mass, stiffness, damping, springDuration): (head, parameters) = (1, (mass, stiffness, damping, springDuration))
        case let .bezier(a, b, c, d): (head, parameters) = (2, (a, b, c, d))
        }
        append(head | (timing.hasFiniteParameters ? 1 << 8 : 0))
        append(parameters)
        append(timing.duration.bitPattern)
        append(timing.delay.bitPattern)
    }
}

private struct Clock {
    typealias Entry = (layer: LoomAnimationLayer?, done: ((Bool) -> Void)?)

    let handle = loom_clock_timeline_new()
    var held: [LoomAnimationLayer?] = []
    var running = 0
    var entries: [Entry] = []
    var free: [UInt64] = []
    var spare = LoomAnimationTimeline.Transaction()
    var reply: [UInt64] = []

    static func index(of place: UInt64) -> Int { Int(place & 0xffff_ffff) }

    static func property(of word: UInt64) -> LoomAnimationProperty { word & 0xff == 0 ? .positionX : word & 0xff == 1 ? .positionY : .opacity }

    mutating func letGo(_ layer: LoomAnimationLayer, of timeline: LoomAnimationTimeline?) {
        if layer.running == 0, layer.timeline === timeline, let place = layer.place { held[Self.index(of: place)] = nil }
    }

    mutating func place(of layer: LoomAnimationLayer) -> UInt64 {
        if let place = layer.place { return place }
        step([0, layer.model.positionX.bitPattern, layer.model.positionY.bitPattern, layer.model.opacity.bitPattern], changes: 0)
        layer.place = reply[4]
        if Self.index(of: reply[4]) == held.count { held.append(nil) }
        return reply[4]
    }

    private mutating func token(for entry: Entry) -> UInt64 {
        guard let token = free.popLast() else {
            entries.append(entry)
            return UInt64(entries.count)
        }
        entries[Int(token) - 1] = entry
        return token
    }

    mutating func commit(_ transaction: inout LoomAnimationTimeline.Transaction, at time: Double, to timeline: LoomAnimationTimeline) -> (Int, [(entry: Entry, success: Bool)]) {
        transaction.words[1] = time.bitPattern
        transaction.words[2] = UInt64(transaction.changes.count)
        for change in transaction.changes {
            let layer = change.layer
            if change.isAnimated || change.completion != nil {
                transaction.words[change.start + 3] = token(for: (change.isAnimated ? layer : nil, change.completion))
            }
            guard layer.timeline === timeline else { continue }
            let place = place(of: layer)
            transaction.words[change.start] = place
            held[Self.index(of: place)] = layer
            if change.isAnimated { layer.running += 1 }
        }
        step(transaction.words, changes: transaction.changes.count)
        return (Int(reply[0]), takeFinished())
    }

    mutating func step(_ input: [UInt64], changes: Int) {
        let capacity = 5 + 4 * running + 6 * changes
        if reply.count < capacity { reply = [UInt64](repeating: 0, count: max(capacity, 16)) }
        let answer = loom_clock_timeline_step(handle, input, input.count * 8, &reply, capacity * 8)
        precondition(answer == LOOM_BRIDGE_DONE, "the clock refused a call")
        running = Int(reply[3])
        for at in stride(from: 5 + 2 * Int(reply[0]), to: 5 + 2 * Int(reply[0] + reply[1]), by: 2) {
            held[Int(reply[at] >> 8)]!.model[Self.property(of: reply[at])] = Double(bitPattern: reply[at + 1])
        }
    }

    mutating func takeFinished() -> [(entry: Entry, success: Bool)] {
        let first = 5 + 2 * Int(reply[0] + reply[1])
        return (0 ..< Int(reply[2])).map {
            let token = reply[first + 2 * $0]
            var entry: Entry = (nil, nil)
            swap(&entry, &entries[Int(token) - 1])
            free.append(token)
            return (entry, reply[first + 2 * $0 + 1] == 1)
        }
    }
}

public final class LoomAnimationTimeline {
    public struct Transaction {
        fileprivate var changes: [Change] = []
        fileprivate var words: [UInt64] = [2, 0, 0]

        public mutating func set(_ layer: LoomAnimationLayer, _ property: LoomAnimationProperty, to value: Double,
                                 timing: LoomAnimationTiming? = nil, keyframes: [LoomAnimationKeyframe] = [],
                                 segments: [StrokeKeyframes.Segment]? = nil,
                                 completion: ((Bool) -> Void)? = nil) {
            changes.append(Change(layer: layer, completion: completion, isAnimated: timing != nil, start: words.count))
            let hasFrames = !keyframes.isEmpty || segments != nil
            words.append(.max)
            words.append(property == .positionX ? 0 : property == .positionY ? 1 : 2)
            words.append(value.bitPattern)
            words.append(0)
            words.append((timing == nil ? 0 : 1) | (hasFrames ? 2 : 0) | (segments == nil ? 0 : 4))
            if let timing { words.append(timing) }
            guard hasFrames else { return }
            words.append(UInt64(keyframes.count))
            for frame in keyframes { words += [frame.time.bitPattern, frame.value.bitPattern] }
            guard let segments else { return }
            words.append(UInt64(segments.count))
            for segment in segments {
                guard case let .eased(e) = segment else { words += [segment == .hold ? 0 : 1, 0, 0, 0, 0]; continue }
                words += [2, e.x1.bitPattern, e.y1.bitPattern, e.x2.bitPattern, e.y2.bitPattern]
            }
        }
    }

    private let render: ([LoomAnimationUpdate]) -> Void
    private var clock = Clock()
    private var released: [UInt64] = []
    private let releasing = NSLock()
    private var shown: [LoomAnimationUpdate] = []
    private var delivering = false
    private var pending: [() -> Void] = []

    public init(render: @escaping ([LoomAnimationUpdate]) -> Void = { _ in }) {
        self.render = render
    }

    deinit { _ = loom_clock_timeline_free(clock.handle) }

    public var hasAnimations: Bool { clock.running > 0 }
    package var placesMade: Int { clock.held.count }

    public func makeLayer(_ state: LoomLayerState = .init()) -> LoomAnimationLayer {
        LoomAnimationLayer(state, timeline: self)
    }

    public func remove(_ layer: LoomAnimationLayer) {
        guard layer.timeline === self else { return }
        layer.timeline = nil
        guard let place = layer.place else { return }
        giveBackDroppedPlaces()
        clock.step([1, place], changes: 0)
        layer.running = 0
        clock.letGo(layer, of: nil)
        let cancelled = clock.takeFinished().compactMap(\.entry.done)
        let deliver = { for callback in cancelled { callback(false) } }
        if delivering { pending.append(deliver) } else { performDelivery(deliver) }
    }

    public func commit(at time: Double, _ changes: (inout Transaction) -> Void) {
        var transaction = Transaction()
        swap(&transaction, &clock.spare)
        transaction.words.reserveCapacity(15)
        changes(&transaction)
        if delivering {
            pending.append { [transaction] in
                var transaction = transaction
                self.applyNow(&transaction, at: time)
            }
        } else {
            performDelivery { applyNow(&transaction, at: time) }
        }
    }

    public func advance(to time: Double) { commit(at: time) { _ in } }

    func performDelivery(_ body: () -> Void) {
        guard !delivering else { return body() }
        delivering = true
        body()
        var batch: [() -> Void] = []
        while !pending.isEmpty {
            swap(&batch, &pending)
            batch.reverse()
            while let next = batch.popLast() { next() }
        }
        delivering = false
    }

    func forget(_ place: UInt64) {
        releasing.withLock { released.append(place) }
    }

    private func giveBackDroppedPlaces() {
        var dropped: [UInt64] = []
        releasing.withLock { swap(&dropped, &released) }
        for place in dropped { clock.step([1, place], changes: 0) }
    }

    private func show(_ updates: Int, of reply: [UInt64], on held: [LoomAnimationLayer?]) {
        var batch: [LoomAnimationUpdate] = []
        swap(&batch, &shown)
        for at in stride(from: 5, to: 5 + 2 * updates, by: 2) {
            let layer = held[Int(reply[at] >> 8)]!, property = Clock.property(of: reply[at]), value = Double(bitPattern: reply[at + 1])
            layer.presentation[property] = value
            batch.append(LoomAnimationUpdate(layer: layer, property: property, value: value))
        }
        render(batch)
        batch.removeAll(keepingCapacity: true)
        swap(&batch, &shown)
    }

    private func applyNow(_ transaction: inout Transaction, at timestamp: Double) {
        giveBackDroppedPlaces()
        let (updates, finished) = clock.commit(&transaction, at: timestamp, to: self)
        if updates > 0 { show(updates, of: clock.reply, on: clock.held) }
        for (entry, _) in finished {
            guard let layer = entry.layer, layer.timeline === self else { continue }
            layer.running -= 1
            clock.letGo(layer, of: self)
        }
        for change in transaction.changes { clock.letGo(change.layer, of: self) }
        if transaction.words.count < 256 {
            transaction.changes.removeAll(keepingCapacity: true)
            transaction.words.removeLast(transaction.words.count - 3)
            swap(&transaction, &clock.spare)
        }
        for (entry, success) in finished { entry.done?(success) }
    }
}
