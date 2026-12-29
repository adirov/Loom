import Foundation
import LoomCore
import LoomCoreAnimationCA

final class LoomFlightLanding: LoomFlightLandingEntry {
    let record: LoomFlightRecord
    weak var view: LoomView?
    let host: LoomPresentationHost
    let identity: UInt64, standInEnd: Double

    @discardableResult init(_ record: LoomFlightRecord, in view: LoomView, overlay: LoomPresentationHost, identity: UInt64, hold: Double) {
        (self.record, self.view, self.identity) = (record, view, identity)
        standInEnd = record.standInEnd(since: CACurrentMediaTime(), hold: hold)
        host = LoomFlights.unclippedHost(frame: .zero)
        overlay.addSubview(host)
        LoomFlights.registry.add(self)
        DispatchQueue.main.asyncAfter(deadline: .now() + hold) { [weak self] in if let self { LoomFlights.land(self) } }
    }
}

private final class MacFlightHost: LoomPageFlightHost {
    private weak var window: LoomHostWindow?

    init(_ window: LoomHostWindow) { self.window = window }

    func launch(_ launch: LoomFlightLaunch, known: [LoomFlightWeakElement], concealsElement: Element?) -> Bool {
        guard let window else { return false }
        let record = LoomFlights.registry.launch(launch, in: window, known: known, concealedElement: concealsElement)
        for page in LoomRustSession.pages { page.rememberTargets(record, in: window) }
        if launch.parks { record.parked = LoomFlights.park(launch, in: window) }
        if let source = launch.conceals?.appKitLayer { LoomLayerConceal.hide([source], key: LoomFlights.concealKey) }
        LoomFlights.notifyChanged()
        DispatchQueue.main.asyncAfter(deadline: .now() + launch.wait) { [weak record] in
            if let record, LoomFlights.pending.contains(where: { $0 === record }) { LoomFlights.drop(record, animated: true) }
        }
        return true
    }

    func cancelPending(_ id: String, animated: Bool) {
        for record in LoomFlights.pending where record.isFlight(id, in: window) { LoomFlights.drop(record, animated: animated) }
    }

    func cancel(_ id: String, animated: Bool) {
        cancelPending(id, animated: animated)
        for landing in LoomFlights.landings where landing.record.isFlight(id, in: window) { LoomFlights.land(landing) }
    }

    func isPending(_ id: String) -> Bool { LoomFlights.registry.isPending(id, in: window) }
    func isLanding(_ id: String) -> Bool { LoomFlights.registry.isLanding(id, in: window) }
}

extension LoomFlights {
    static var registry = LoomFlightRegistry<LoomFlightLanding>()
    static var pending: [LoomFlightRecord] { registry.pending }
    static var landings: [LoomFlightLanding] { registry.landings }
    static let concealKey = "loom.flight.conceal"

    static func defaultHost(_ window: LoomHostWindow) -> LoomFlightHost? { MacFlightHost(window) }

    static func ghost(named name: String) -> LoomPixelImage? { registry.snapshot(named: name) }

    static func reveal(_ record: LoomFlightRecord) {
        guard let source = registry.revealed(by: record)?.appKitLayer else { return }
        LoomLayerConceal.show([source], key: concealKey)
    }

    static func take(_ record: LoomFlightRecord) -> LoomHostLayer? {
        registry.take(record)
        defer { record.parked = nil }
        return record.parked
    }

    static func drop(_ record: LoomFlightRecord, animated: Bool) {
        if let parked = take(record) {
            if animated { fadeParked(parked, record.launch.drop) { releaseOverlay(record.window) } }
            else { parked.removeFromSuperlayer() }
        }
        reveal(record)
        releaseOverlay(record.window)
        notifyChanged()
    }

    static func land(_ landing: LoomFlightLanding) {
        guard registry.finish(landing) else { return }
        LoomLayerTransaction.still {
            landing.view?.rustPage?.showRoutesAgain()
            landing.host.removeFromSuperview()
            reveal(landing.record)
        }
        releaseOverlay(landing.record.window)
        notifyChanged()
    }
}

extension LoomView {
    func flightSource(_ id: String, capture: Bool) -> (Element, CGRect, LoomHostLayer?, LoomPixelImage?)? {
        rustPage?.flightSource(id, capture: capture)
    }
}
