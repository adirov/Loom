import CLoomBridge
import Foundation
import LoomBridge
import LoomCore
protocol LoomSegmentsWheelTarget: AnyObject {
    var maximumScrollOffset: CGFloat { get }
    func scrollWheel(deltaX: CGFloat, deltaY: CGFloat, shift: Bool) -> Bool
}

struct LoomSegmentsWheel<Event: LoomInputEvent> {
    enum Route { case consumed, passes(earlier: [Event]) }
    private var router: LoomBridgeObject?, held: [Event] = []
    private weak var owner: LoomSegmentsWheelTarget?
    var isLatched: Bool { owner != nil }

    mutating func route(_ event: Event, target: () -> LoomSegmentsWheelTarget?) -> Route {
        if router == nil { router = try? LoomBridgeObject(loom_horizontal_open(true)) }
        guard let id = router?.id else { return .passes(earlier: []) }
        let p = UInt64(event.eventPhase.rawValue), m = UInt64(event.eventMomentum.rawValue)
        let layer = loom_horizontal_lookup(id, p, m, owner != nil) ? target() : owner
        let r = loom_horizontal_turn(id, .init(x: event.scrollingDeltaX, y: event.scrollingDeltaY, offset: 0, limit: Double(layer?.maximumScrollOffset ?? 0), phase: p, momentum: m,
            precise: event.hasPreciseScrollingDeltas, shift: event.eventModifiers.contains(.shift), present: layer != nil, rendered: false, horizontal: false, passes: false, rtl: false, pager: false))
        let earlier = r.release ? held : []
        if r.clear { held.removeAll() }
        if r.hold { held.append(event) }
        owner = r.keep ? layer : nil
        if r.scroll, layer?.scrollWheel(deltaX: r.x, deltaY: r.y, shift: r.shift) != true, r.check { return .passes(earlier: []) }
        return r.target ? .consumed : .passes(earlier: earlier)
    }
}
