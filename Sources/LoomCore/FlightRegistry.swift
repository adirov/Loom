import CLoomBridge
import Foundation

public final class LoomFlightRecord {
    public static let ghostPrefix = "loom.flight:"

    public let serial: Int, launch: LoomFlightLaunch, picture: AnyObject?
    package private(set) weak var window: AnyObject?
    package var known: [LoomFlightWeakElement]
    package var pageTargets: [ObjectIdentifier: [Value]] = [:]
    package var parked: LoomHostLayer?
    public private(set) weak var concealedElement: Element?

    init(serial: Int, launch: LoomFlightLaunch, picture: AnyObject?, window: AnyObject, known: [LoomFlightWeakElement], concealedElement: Element? = nil) {
        (self.serial, self.launch, self.picture) = (serial, launch, picture)
        (self.window, self.known, self.concealedElement) = (window, known, concealedElement)
    }

    package var hasSnapshot: Bool { loom_flight_snapshot(launch.snapshot != nil, picture != nil) }
    package var ghost: String { Self.ghostPrefix + String(serial) }

    package func isKnown(_ element: Element) -> Bool { known.contains { $0.element === element } }

    public func isFlight(_ id: String, in window: AnyObject?) -> Bool { loom_flight_same(launch.id == id, self.window === window) }
}

public struct LoomFlightWeakElement {
    package private(set) weak var element: Element?

    public static func targets(of id: String, in root: Element) -> [LoomFlightWeakElement] {
        var known: [LoomFlightWeakElement] = []
        root.forEachDescendant { e in
            if e.style.flightTargetId == id { known.append(LoomFlightWeakElement(element: e)) }
        }
        return known
    }

    public static func merged(_ lists: [[LoomFlightWeakElement]]) -> [LoomFlightWeakElement] {
        var seen: Set<ObjectIdentifier> = []
        return lists.joined().filter { entry in
            guard let element = entry.element else { return false }
            return seen.insert(ObjectIdentifier(element)).inserted
        }
    }
}

public protocol LoomFlightLandingEntry: AnyObject {
    var record: LoomFlightRecord { get }
}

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

    package func usesOverlay(of window: AnyObject) -> Bool {
        pending.contains { $0.window === window && $0.parked != nil } || landings.contains { $0.record.window === window }
    }

    public func holdsConcealed(_ layer: LoomHostLayer) -> Bool {
        pending.contains { $0.launch.conceals === layer } || landings.contains { $0.record.launch.conceals === layer }
    }

    public func holdsConcealed(_ element: Element) -> Bool {
        pending.contains { $0.concealedElement === element } || landings.contains { $0.record.concealedElement === element }
    }

    public func revealed(by record: LoomFlightRecord) -> LoomHostLayer? {
        record.launch.conceals.flatMap { holdsConcealed($0) ? nil : $0 }
    }

    public func revealedElement(by record: LoomFlightRecord) -> Element? {
        record.concealedElement.flatMap { holdsConcealed($0) ? nil : $0 }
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
