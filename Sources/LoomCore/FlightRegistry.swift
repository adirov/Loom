import CLoomBridge
import Foundation

public final class LoomFlightRecord {
    public static let ghostPrefix = "loom.flight:"

    package let deadline: Double
    public let serial: Int, launch: LoomFlightLaunch
    public package(set) var picture: AnyObject?
    package var capture: (() -> AnyObject?)?
    package private(set) weak var window: AnyObject?
    private var pageTargets: [UInt64: [Value]] = [:]
    package var parked: LoomHostLayer?
    public private(set) weak var concealedElement: Element?

    init(serial: Int, launch: LoomFlightLaunch, at time: Double, picture: AnyObject?, window: AnyObject, concealedElement: Element? = nil) {
        deadline = time + launch.wait
        (self.serial, self.launch, self.picture) = (serial, launch, picture)
        (self.window, self.concealedElement) = (window, concealedElement)
    }

    package var hasSnapshot: Bool { loom_flight_snapshot(launch.snapshot != nil, picture != nil) }
    package var ghost: String { Self.ghostPrefix + String(serial) }

    package func rememberTargets(in page: LoomRustSession) {
        guard let handle = page.handle, pageTargets[handle.id] == nil, var reply = handle.observe([.string("flightKnown"), .string(launch.id)]) else { return }
        var ids: [Value] = []
        while let id = reply.integer(8) { ids.append(.int(Int(truncatingIfNeeded: id))) }
        if reply.isAtEnd { pageTargets[handle.id] = ids }
    }

    package enum Delivery {
        case pending, excluded, expired, landed([(UInt64, Double)])
        package var isExpired: Bool { if case .expired = self { return true }; return false }
    }

    package func deliver(to page: LoomRustSession, since: Double, mediaOffset: Double = 0, visible: CGRect, rect: (CGRect) -> CGRect, point: (CGPoint) -> CGPoint) -> Delivery? {
        guard let handle = page.handle else { return nil }
        func box(_ r: CGRect) -> Value { .list([.double(r.minX), .double(r.minY), .double(r.width), .double(r.height)]) }
        let points: [Value] = launch.anchors.map { key, p in
            let local = point(p)
            return .list([.string(key), .double(local.x), .double(local.y)])
        }
        var result: Delivery?
        _ = page.accept([.string("flight"), .string(launch.id), .double(mediaOffset + since), box(rect(launch.frame)),
            box(rect(launch.snapshotFrame ?? launch.frame)), .double(launch.cornerRadius), hasSnapshot ? .string(ghost) : .null,
            .list(points), box(visible), .list(pageTargets[handle.id] ?? []), .double(mediaOffset + deadline)], reply: { reply in
            switch reply.byte() {
            case 0: result = .pending
            case 1: result = .excluded
            case 2: result = .expired
            case 3:
                result = reply.items(minimum: 16) { r -> (UInt64, Double)? in
                    guard let id = r.integer(8), let hold = r.double() else { return nil }
                    return (id, hold)
                }.map(Delivery.landed)
            default: break
            }
            if !reply.isAtEnd { result = nil }
        })
        return result
    }

    package func standInEnd(since: Double, hold: Double) -> Double { loom_flight_end(since, hold, launch.timeout) }

    public func isFlight(_ id: String, in window: AnyObject?) -> Bool { loom_flight_same(launch.id == id, self.window === window) }
}

extension LoomRustReader {
    package mutating func flightMount(in root: Element) -> Element? {
        guard count() == Int(root.node), let depth = count() else { return nil }
        var element = root
        for _ in 0..<depth {
            guard let node = count(), let ordinal = count() else { return nil }
            let children = element.children.lazy.filter { $0.node == node }
            if ordinal == UInt32.max {
                guard let key = value(), let child = children.first(where: { $0.key == key }) else { return nil }
                element = child
            } else {
                guard let child = children.dropFirst(ordinal).first else { return nil }
                element = child
            }
        }
        return element
    }
}

extension LoomRustSession {
    package func flightPart(_ operation: String, _ selector: Value, in root: Element?) -> (Element, CGRect)? {
        guard let root, var reply = handle?.observe([.string(operation), selector, .string("mount")]),
              let frame = reply.rect(), let part = reply.flightMount(in: root), reply.isAtEnd else { return nil }
        return (part, frame)
    }
}

public struct LoomFlightWeakElement {
    package private(set) weak var element: Element?

    package static func targets(of id: String, in page: LoomRustSession?, root: Element?) -> [Self] {
        guard let page, var reply = page.handle?.observe([.string("flightKnown"), .string(id)]) else { return [] }
        var known: [Self] = []
        while let identity = reply.integer(8) {
            if let (element, _) = page.flightPart("flightRoute", .int(Int(truncatingIfNeeded: identity)), in: root), element.style.flightTargetId == id {
                known.append(Self(element: element))
            }
        }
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
    public mutating func launch(_ launch: LoomFlightLaunch, picture: AnyObject? = nil, in window: AnyObject, known: [LoomFlightWeakElement], concealedElement: Element? = nil, at time: Double = LoomTraceClock.uptime()) -> LoomFlightRecord {
        serial &+= 1
        let record = LoomFlightRecord(serial: serial, launch: launch, at: time, picture: picture, window: window, concealedElement: concealedElement)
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
