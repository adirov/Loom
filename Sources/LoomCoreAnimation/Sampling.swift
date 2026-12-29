import CLoomBridge

extension LoomScalarTrack {
    public var isValid: Bool {
        guard duration.isFinite, duration > 0 else { return false }
        switch values {
        case let .tween(from, to):
            return from.isFinite && to.isFinite
        case let .keyframes(keys):
            guard keys.first?.at == 0, keys.last?.at == 1 else { return false }
            var previous = -1.0
            for key in keys {
                guard key.at > previous, key.value.isFinite else { return false }
                previous = key.at
            }
            return true
        }
    }

    public func sample(elapsed: Double) -> Double? {
        guard elapsed.isFinite, isValid else { return nil }
        let t = loom_clock_phase(curve == .linear ? 0 : curve == .easeOut ? 1 : 2, elapsed, duration, repeats)
        switch values {
        case let .tween(from, to):
            return (1 - t) * from + t * to
        case let .keyframes(keys):
            for i in 1..<keys.count where keys[i].at >= t {
                let a = keys[i - 1], b = keys[i]
                let u = (t - a.at) / (b.at - a.at)
                return (1 - u) * a.value + u * b.value
            }
            return keys.last?.value
        }
    }
}
