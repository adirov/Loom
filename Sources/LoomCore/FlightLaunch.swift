import CLoomBridge
import Foundation
import LoomGeometry

private extension LoomControlRect {
    var flightFrame: CGRect { CGRect(x: x, y: y, width: width, height: height) }
}

public struct LoomFlightDrop {
    public var scale: CGFloat, duration: Double, fadeDuration: Double, spring: Bool

    public init(scale: CGFloat = 1, duration: Double = 0.15, fadeDuration: Double? = nil, spring: Bool = false) {
        (self.scale, self.spring) = (scale, spring)
        let look = loom_flight_drop(scale, duration, fadeDuration ?? duration, spring, .nan)
        (self.duration, self.fadeDuration) = (look.duration, look.fade)
    }

    public static let fade = LoomFlightDrop()

    public static func shrink(to scale: CGFloat, duration: Double, fadeDuration: Double) -> LoomFlightDrop {
        LoomFlightDrop(scale: scale, duration: duration, fadeDuration: fadeDuration, spring: true)
    }
}

extension LoomFlightDrop {
    package struct Track: Equatable {
        package let keyPath: String, to: CGFloat, curve: LoomCurve
    }

    package var tracks: [Track] {
        let kind: LoomCurve.Kind = spring ? .spring(mass: 3, stiffness: 1000, damping: 500, springDuration: 0.5) : .timing("easeInOut")
        let fade = Track(keyPath: "opacity", to: 0, curve: LoomCurve(kind: kind, duration: fadeDuration, delay: 0))
        return !loom_flight_drop(scale, duration, fadeDuration, spring, .nan).zoom ? [fade] : [fade, Track(keyPath: "transform.scale", to: scale, curve: LoomCurve(kind: kind, duration: duration, delay: 0))]
    }

    public var span: Double { loom_flight_drop(scale, duration, fadeDuration, spring, .nan).span }

    public func look(at elapsed: Double) -> (opacity: Double, scale: Double) {
        let look = loom_flight_drop(scale, duration, fadeDuration, spring, elapsed)
        return (look.opacity, look.scale)
    }
}

public struct LoomFlightLaunch {
    public var id: String, frame: CGRect, cornerRadius: CGFloat
    public var snapshot: LoomPixelImage?, snapshotFrame: CGRect?, anchors: [String: CGPoint]
    public var parks: Bool, timeout: Double, drop: LoomFlightDrop
    public weak var conceals: LoomHostLayer?

    public init(id: String, frame: CGRect, cornerRadius: CGFloat = 0, snapshot: LoomPixelImage? = nil, snapshotFrame: CGRect? = nil,
                anchors: [String: CGPoint] = [:], parks: Bool = false, timeout: Double = 1, drop: LoomFlightDrop = .fade, conceals: LoomHostLayer? = nil) {
        (self.id, self.frame, self.cornerRadius) = (id, frame, cornerRadius)
        (self.snapshot, self.snapshotFrame, self.anchors) = (snapshot, snapshotFrame, anchors)
        (self.parks, self.timeout, self.drop, self.conceals) = (parks, timeout, drop, conceals)
    }

    public var isVisible: Bool { loom_flight_visible(.init(frame)) }
    public var wait: Double { loom_flight_wait(timeout) }

    public static func source(of id: String, in root: Element, isRendered: (Element) -> Bool = \.rendered) -> Element? {
        if root.style.flightSource == id { return root }
        var source: Element?
        root.forEachDescendant { e in
            if source == nil, e.style.flightSource == id, isRendered(e) { source = e }
        }
        return source
    }

    public static func prepare(id: String, in root: Element, isRendered: (Element) -> Bool = \.rendered, localFrame: (Element) -> CGRect = \.layoutFrameInRoot) -> (source: Element, frame: CGRect)? {
        guard let source = source(of: id, in: root, isRendered: isRendered) else { return nil }
        let frame = localFrame(source)
        guard loom_flight_visible(.init(frame)) else { return nil }
        return (source, frame)
    }
}

public struct LoomFlightTarget {
    public let hold: Double, standsIn: Bool
    private let inset: CGRect?

    package init(_ value: Value) {
        guard case let .record(fields) = value else { (hold, standsIn, inset) = (0.5, false, nil); return }
        hold = loom_flight_hold(fields["hold"]?.asDouble ?? .nan)
        standsIn = fields["standIn"]?.isTruthy == true
        let sides = fields["content"]?.asList?.map { $0.asDouble ?? .nan } ?? []
        let rect = loom_flight_inset(sides, sides.count)
        inset = rect.width == 0 ? nil : rect.flightFrame
    }

    package func content(in frame: CGRect) -> CGRect {
        loom_flight_content(.init(inset ?? .zero), .init(frame)).flightFrame
    }
}

public struct LoomFlightArrival {
    public struct Spot {
        public let element: Element, frame: CGRect, target: LoomFlightTarget
        package let content: CGRect

        package init(element: Element, frame: CGRect) {
            (self.element, self.frame) = (element, frame)
            target = LoomFlightTarget(element.style.flightTarget)
            content = target.content(in: frame)
        }
    }

    package let spots: [Spot], source: CGRect, snapshot: CGRect, anchors: [String: CGPoint]
    public let since: TimeInterval
    package let union: CGRect

    package init(spots: [Spot], source: CGRect, snapshot: CGRect, anchors: [String: CGPoint], since: TimeInterval) {
        (self.spots, self.source, self.snapshot) = (spots, source, snapshot)
        (self.anchors, self.since) = (anchors, since)
        union = spots.reduce(CGRect.null) { $0.union($1.content) }
    }

    public init(of record: LoomFlightRecord, at spots: [Spot], since: TimeInterval, rect: (CGRect) -> CGRect, point: (CGPoint) -> CGPoint) {
        let launch = record.launch
        self.init(spots: spots, source: rect(launch.frame), snapshot: rect(launch.snapshotFrame ?? launch.frame), anchors: launch.anchors.mapValues(point), since: since)
    }

    public func standInEnd(at spot: Spot, of record: LoomFlightRecord) -> TimeInterval { loom_flight_end(since, spot.target.hold, record.launch.timeout) }

    public static func spots(for record: LoomFlightRecord, in root: Element, visible: CGRect, isRendered: (Element) -> Bool = { $0.rendered && $0.renderObject != nil }, frame: (Element) -> CGRect) -> [Spot] {
        var spots: [Spot] = []
        root.forEachDescendant { e in
            guard e.style.flightTargetId == record.launch.id, !record.isKnown(e), isRendered(e) else { return }
            spots.append(Spot(element: e, frame: frame(e)))
        }
        return spots.allSatisfy { loom_flight_accepts(.init($0.frame), .init(visible)) } ? spots : []
    }

    public func landing(at index: Int, of record: LoomFlightRecord) -> LoomRecord {
        let spot = spots[index], origin = spot.frame.origin
        func point(_ p: CGPoint) -> Value {
            .record(["x": .double(p.x - origin.x), "y": .double(p.y - origin.y)])
        }
        func rect(_ r: CGRect) -> Value {
            .record(["x": .double(r.minX - origin.x), "y": .double(r.minY - origin.y), "w": .double(r.width), "h": .double(r.height)])
        }
        return ["x": .double(source.minX - origin.x), "y": .double(source.minY - origin.y), "w": .double(source.width), "h": .double(source.height),
                "since": .double(since), "r": .double(record.launch.cornerRadius), "tw": .double(spot.frame.width), "th": .double(spot.frame.height),
                "anchors": .record(LoomRecord(anchors.mapValues(point))), "ghost": record.hasSnapshot ? .string(record.ghost) : .null,
                "snapshot": rect(snapshot), "content": rect(spot.content), "union": rect(union),
                "count": .int(spots.count), "index": .int(index), "id": .string(record.launch.id)]
    }

    public func crop(_ frame: CGRect) -> CGRect? {
        let crop = loom_flight_crop(.init(frame), .init(union))
        return crop.width == 0 ? nil : crop.flightFrame
    }
}

extension Element {
    public var layoutFrameInRoot: CGRect { frameInRoot(from: frame, countsPins: false) }

    package func frameInRoot(from start: CGRect, countsPins: Bool = true, pose: (Element) -> CGAffineTransform? = { _ in nil }) -> CGRect {
        var r = start
        var child = self
        while let x = child.parent {
            if countsPins, let shift = x.pinnedShift(of: child) { r.origin.y += shift }
            child = x
            if !x.kind.isTransparent {
                r.origin.x += x.frame.minX - (x.kind.isScroll ? x.scrollOffset.x : 0)
                r.origin.y += x.frame.minY - (x.kind.isScroll ? x.scrollOffset.y : 0)
                if let t = pose(x) { r = r.applying(t) }
            }
        }
        return r
    }

    public var flightHandler: (element: Element, action: Int32)? {
        var holder: Element? = self
        while let current = holder {
            if let action = current.style.onFlight { return (current, action) }
            holder = current.parent
        }
        return nil
    }
}
