import Foundation
import LoomGeometry

public struct LoomFlightDrop {
    public var scale: CGFloat, duration: Double, fadeDuration: Double, spring: Bool

    public init(scale: CGFloat = 1, duration: Double = 0.15, fadeDuration: Double? = nil, spring: Bool = false) {
        (self.scale, self.spring) = (scale, spring)
        (self.duration, self.fadeDuration) = (max(0.01, duration), max(0.01, fadeDuration ?? duration))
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
        return scale == 1 ? [fade] : [fade, Track(keyPath: "transform.scale", to: scale, curve: LoomCurve(kind: kind, duration: duration, delay: 0))]
    }

    public var span: Double { max(duration, fadeDuration) }

    public func look(at elapsed: Double) -> (opacity: Double, scale: Double) {
        func value(_ keyPath: String) -> Double {
            tracks.first { $0.keyPath == keyPath }.map { 1 + (Double($0.to) - 1) * $0.curve.progress(at: elapsed) } ?? 1
        }
        return (min(1, max(0, value("opacity"))), max(0, value("transform.scale")))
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

    public var isVisible: Bool { frame.width > 0 && frame.height > 0 }
    public var wait: Double { max(0.05, timeout) }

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
        guard frame.width > 0, frame.height > 0 else { return nil }
        return (source, frame)
    }
}

public struct LoomFlightTarget {
    public let hold: Double, standsIn: Bool
    private let inset: CGRect?

    package init(_ value: Value) {
        guard case let .record(fields) = value else {
            (hold, standsIn, inset) = (0.5, false, nil)
            return
        }
        hold = fields["hold"]?.asDouble.flatMap { $0.isFinite ? min(5, max(0, $0)) : nil } ?? 0.5
        standsIn = fields["standIn"]?.isTruthy == true
        let sides = fields["content"]?.asList?.map { CGFloat($0.asDouble ?? .nan) } ?? []
        inset = sides.count == 4 && sides.allSatisfy(\.isFinite) && sides[2] > 0 && sides[3] > 0
            ? CGRect(x: sides[0], y: sides[1], width: sides[2], height: sides[3]) : nil
    }

    package func content(in frame: CGRect) -> CGRect {
        inset?.offsetBy(dx: frame.minX, dy: frame.minY) ?? frame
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

    package let spots: [Spot]
    package let source: CGRect, snapshot: CGRect
    package let anchors: [String: CGPoint]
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

    public func standInEnd(at spot: Spot, of record: LoomFlightRecord) -> TimeInterval { since + spot.target.hold + record.launch.timeout }

    public static func spots(for record: LoomFlightRecord, in root: Element, visible: CGRect, isRendered: (Element) -> Bool = { $0.rendered && $0.renderObject != nil }, frame: (Element) -> CGRect) -> [Spot] {
        var spots: [Spot] = []
        root.forEachDescendant { e in
            guard e.style.flightTargetId == record.launch.id, !record.isKnown(e), isRendered(e) else { return }
            spots.append(Spot(element: e, frame: frame(e)))
        }
        return spots.allSatisfy { $0.frame.width > 0 && $0.frame.height > 0 && visible.contains($0.frame.insetBy(dx: 1, dy: 1)) } ? spots : []
    }

    public func landing(at index: Int, of record: LoomFlightRecord) -> LoomRecord {
        let spot = spots[index]
        let origin = spot.frame.origin
        func point(_ x: CGFloat, _ y: CGFloat) -> [String: Value] {
            ["x": .double(Double(x - origin.x)), "y": .double(Double(y - origin.y))]
        }
        func rect(_ rect: CGRect) -> [String: Value] {
            point(rect.minX, rect.minY).merging(["w": .double(Double(rect.width)), "h": .double(Double(rect.height))]) { $1 }
        }
        var fields = rect(source)
        fields["since"] = .double(since)
        fields["r"] = .double(Double(record.launch.cornerRadius))
        fields["tw"] = .double(Double(spot.frame.width))
        fields["th"] = .double(Double(spot.frame.height))
        fields["anchors"] = .record(LoomRecord(anchors.mapValues { .record(LoomRecord(point($0.x, $0.y))) }))
        fields["ghost"] = record.hasSnapshot ? .string(record.ghost) : .null
        fields["snapshot"] = .record(LoomRecord(rect(snapshot)))
        fields["content"] = .record(LoomRecord(rect(spot.content)))
        fields["union"] = .record(LoomRecord(rect(union)))
        fields["count"] = .int(spots.count)
        fields["index"] = .int(index)
        fields["id"] = .string(record.launch.id)
        return LoomRecord(fields)
    }

    public func crop(_ frame: CGRect) -> CGRect? {
        guard union.width > 0, union.height > 0 else { return nil }
        let shown = frame.intersection(union)
        guard !shown.isEmpty else { return nil }
        return CGRect(x: (shown.minX - union.minX) / union.width, y: (shown.minY - union.minY) / union.height,
                      width: shown.width / union.width, height: shown.height / union.height)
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
