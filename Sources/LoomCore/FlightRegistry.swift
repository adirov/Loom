import CLoomBridge
import Foundation

public final class LoomFlightRecord {
    public static let ghostPrefix = "loom.flight:"

    public let serial: Int, launch: LoomFlightLaunch
    public package(set) var picture: AnyObject?
    package var capture: (() -> AnyObject?)?
    package private(set) weak var window: AnyObject?
    package var known: [LoomFlightWeakElement]
    private var pageTargets: [ObjectIdentifier: [Value]] = [:]
    package var parked: LoomHostLayer?
    public private(set) weak var concealedElement: Element?

    init(serial: Int, launch: LoomFlightLaunch, picture: AnyObject?, window: AnyObject, known: [LoomFlightWeakElement], concealedElement: Element? = nil) {
        (self.serial, self.launch, self.picture) = (serial, launch, picture)
        (self.window, self.known, self.concealedElement) = (window, known, concealedElement)
    }

    package var hasSnapshot: Bool { loom_flight_snapshot(launch.snapshot != nil, picture != nil) }
    package var ghost: String { Self.ghostPrefix + String(serial) }

    package func rememberTargets(in page: LoomRustSession) {
        guard var reply = page.handle?.observe([.string("flightKnown"), .string(launch.id)]) else { return }
        while let id = reply.integer(8) { pageTargets[ObjectIdentifier(page), default: []].append(.int(Int(truncatingIfNeeded: id))) }
    }

    package func deliver(to page: LoomRustSession, since: Double, visible: CGRect, rect: (CGRect) -> CGRect, point: (CGPoint) -> CGPoint) -> [(UInt64, Double)] {
        func box(_ r: CGRect) -> Value { .list([.double(r.minX), .double(r.minY), .double(r.width), .double(r.height)]) }
        let points: [Value] = launch.anchors.map { key, p in
            let local = point(p)
            return .list([.string(key), .double(local.x), .double(local.y)])
        }
        var targets: [(UInt64, Double)] = []
        _ = page.accept([.string("flight"), .string(launch.id), .double(since), box(rect(launch.frame)),
            box(rect(launch.snapshotFrame ?? launch.frame)), .double(launch.cornerRadius), hasSnapshot ? .string(ghost) : .null,
            .list(points), box(visible), .list(pageTargets[ObjectIdentifier(page)] ?? [])], reply: { reply in
            guard let count = reply.count() else { return }
            for _ in 0 ..< count {
                guard let id = reply.integer(8), let hold = reply.double() else { return }
                targets.append((id, hold))
            }
        })
        return targets
    }

    package func standInEnd(since: Double, hold: Double) -> Double { loom_flight_end(since, hold, launch.timeout) }

    package func isKnown(_ element: Element) -> Bool { known.contains { $0.element === element } }
    public func isFlight(_ id: String, in window: AnyObject?) -> Bool { loom_flight_same(launch.id == id, self.window === window) }
}

public struct LoomFlightWeakElement {
    package private(set) weak var element: Element?

    public static func targets(of id: String, in root: Element) -> [LoomFlightWeakElement] {
        var known: [LoomFlightWeakElement] = []
        root.forEachDescendant { if $0.style.flightTargetId == id { known.append(Self(element: $0)) } }
        return known
    }

    public static func merged(_ lists: [[LoomFlightWeakElement]]) -> [LoomFlightWeakElement] {
        var seen: Set<ObjectIdentifier> = []
        return lists.joined().filter { $0.element.map { seen.insert(ObjectIdentifier($0)).inserted } == true }
    }
}

public protocol LoomFlightLandingEntry: AnyObject { var record: LoomFlightRecord { get } }

public struct LoomFlightRegistry<Landing: LoomFlightLandingEntry> {
    public private(set) var pending: [LoomFlightRecord] = []
    public private(set) var landings: [Landing] = []
    private var serial = 0

    public init() {}

    public var isEmpty: Bool { pending.isEmpty && landings.isEmpty }
    public func isPending(_ id: String, in window: AnyObject?) -> Bool { pending.contains { $0.isFlight(id, in: window) } }
    public func isLanding(_ id: String, in window: AnyObject?) -> Bool { landings.contains { $0.record.isFlight(id, in: window) } }

    public func record(named name: String) -> LoomFlightRecord? {
        guard name.hasPrefix(LoomFlightRecord.ghostPrefix), let serial = Int(name.dropFirst(LoomFlightRecord.ghostPrefix.count)) else { return nil }
        return pending.first { $0.serial == serial } ?? landings.first { $0.record.serial == serial }?.record
    }

    package func snapshot(named name: String) -> LoomPixelImage? { record(named: name)?.launch.snapshot }

    package func usesOverlay(of window: AnyObject) -> Bool { pending.contains { $0.window === window && $0.parked != nil } || landings.contains { $0.record.window === window } }

    public func holdsConcealed(_ layer: LoomHostLayer) -> Bool { pending.contains { $0.launch.conceals === layer } || landings.contains { $0.record.launch.conceals === layer } }
    public func holdsConcealed(_ element: Element) -> Bool { pending.contains { $0.concealedElement === element } || landings.contains { $0.record.concealedElement === element } }
    public func revealed(by record: LoomFlightRecord) -> LoomHostLayer? { record.launch.conceals.flatMap { holdsConcealed($0) ? nil : $0 } }
    public func revealedElement(by record: LoomFlightRecord) -> Element? { record.concealedElement.flatMap { holdsConcealed($0) ? nil : $0 } }

    package mutating func removeAll() -> [LoomFlightRecord] {
        defer { (pending, landings) = ([], []) }
        return pending + landings.map(\.record)
    }

    @discardableResult
    public mutating func launch(_ launch: LoomFlightLaunch, picture: AnyObject? = nil, in window: AnyObject, known: [LoomFlightWeakElement], concealedElement: Element? = nil) -> LoomFlightRecord {
        serial &+= 1
        let record = LoomFlightRecord(serial: serial, launch: launch, picture: picture, window: window, known: known, concealedElement: concealedElement)
        pending.append(record)
        return record
    }

    public mutating func take(_ record: LoomFlightRecord) { pending.removeAll { $0 === record } }
    public mutating func add(_ landing: Landing) { landings.append(landing) }

    @discardableResult
    public mutating func finish(_ landing: Landing) -> Bool {
        guard let index = landings.firstIndex(where: { $0 === landing }) else { return false }
        landings.remove(at: index)
        return true
    }
}
