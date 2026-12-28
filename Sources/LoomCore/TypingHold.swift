import Foundation

public final class LoomTypingHold {
    private static var newest: UInt64 = 0
    private static var count: UInt64 = 0
    private static var waiting: [(isReturn: Bool, type: () -> Void)] = []
    private let id: UInt64

    public init(limit: TimeInterval = 2) {
        Self.count += 1
        id = Self.count
        Self.newest = id
        DispatchQueue.main.asyncAfter(deadline: .now() + limit) { [id] in Self.end(id, opened: false) }
    }

    public convenience init?(replacing hold: LoomTypingHold?) {
        guard Self.newest == 0 || Self.newest == hold?.id else { return nil }
        self.init()
    }

    deinit { DispatchQueue.main.async { [id] in Self.end(id, opened: false) } }

    public func end(opened: Bool) { Self.end(id, opened: opened) }

    public static var hasTyped: Bool { !waiting.isEmpty }

    public static func keeps(isReturn: Bool = false, _ type: @escaping () -> Void) -> Bool {
        guard newest != 0 else { return false }
        waiting.append((isReturn, type))
        return true
    }

    private static func end(_ id: UInt64, opened: Bool) {
        guard newest == id else { return }
        let typed = waiting
        (newest, waiting) = (0, [])
        for key in typed where opened || !key.isReturn { key.type() }
    }
}
