import CLoomBridge

public enum LoomBridgeError: Error {
    case refused, failed
}

public enum LoomPageFailure: UInt32, Error {
    public var isLimit: Bool { rawValue >= Self.timerLimit.rawValue }
    case absent = 1, busy, stale, ambiguous, invalid, unavailable, pending, timerLimit, frameLimit, timeLimit, elementLimit, actionLimit, expressionLimit, arenaLimit, stateLimit
}

public final class LoomBridgeObject: Sendable {
    public let id: UInt64

    public init(_ answer: LoomBridgeAnswer) throws {
        if answer.state == LOOM_BRIDGE_REFUSED, let reason = LoomPageFailure(rawValue: answer.reason) { throw reason }
        guard answer.state == LOOM_BRIDGE_DONE else { throw answer.state == LOOM_BRIDGE_REFUSED ? LoomBridgeError.refused : .failed }
        guard answer.reason == 0, answer.length >= 0, answer.id != 0 || answer.length == 0 else { throw LoomBridgeError.failed }
        id = answer.id
    }

    deinit { _ = loom_bridge_free(id) }

    @inlinable
    public func use<R>(_ call: (UInt64) throws -> R) rethrows -> R { try withExtendedLifetime(self) { try call(id) } }
}

extension LoomBridgeAnswer {
    public init(id: UInt64, length: Int, state: UInt32) { self.init(id: id, length: length, state: state, reason: 0) }

    public func bytes() throws -> [UInt8] {
        let kept = try LoomBridgeObject(self)
        if id == 0 && length == 0 { return [] }
        var bytes = [UInt8](repeating: 0, count: length)
        guard withExtendedLifetime(kept, { loom_bridge_read(kept.id, &bytes, bytes.count) }) else { throw LoomBridgeError.failed }
        return bytes
    }

    public func numbers() throws -> [UInt32] {
        let kept = try LoomBridgeObject(self)
        var numbers = [UInt32](repeating: 0, count: length / 4)
        guard withExtendedLifetime(kept, { loom_bridge_read_numbers(kept.id, &numbers, numbers.count) }) else { throw LoomBridgeError.failed }
        return numbers
    }
}
