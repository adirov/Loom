import Foundation
import LoomCore
import LoomNavigation

public protocol LoomFlightHost: AnyObject {
    func launch(_ launch: LoomFlightLaunch) -> Bool
    func launch(_ launch: LoomFlightLaunch, known: [LoomFlightWeakElement], concealsElement: Element?) -> Bool
    func cancel(_ id: String, animated: Bool)
    func isPending(_ id: String) -> Bool
    func isLanding(_ id: String) -> Bool
}

public extension LoomFlightHost {
    func launch(_ launch: LoomFlightLaunch, known: [LoomFlightWeakElement], concealsElement: Element?) -> Bool {
        self.launch(launch)
    }
}

package protocol LoomPageFlightHost: LoomFlightHost { func cancelPending(_ id: String, animated: Bool) }
extension LoomPageFlightHost {
    package func launch(_ launch: LoomFlightLaunch) -> Bool { self.launch(launch, known: [], concealsElement: nil) }
}

public enum LoomFlights {
    public static let ghostPrefix = LoomFlightRecord.ghostPrefix
    public static let didChangeNotification = Notification.Name("LoomFlightsDidChange")
    public static var reduceMotion: () -> Bool = defaultReduceMotion
    public static var host: (LoomHostWindow) -> LoomFlightHost? = defaultHost

    static func defaultReduceMotion() -> Bool {
        LoomStandardLibrary.reduceMotionOverride ?? LoomView.input.reducesMotion
    }

    public static func isPending(_ id: String, in window: LoomHostWindow?) -> Bool { window.flatMap(host)?.isPending(id) == true }
    public static func isLanding(_ id: String, in window: LoomHostWindow?) -> Bool { window.flatMap(host)?.isLanding(id) == true }
    public static func isActive(_ id: String, in window: LoomHostWindow?) -> Bool { isPending(id, in: window) || isLanding(id, in: window) }
    public static func cancel(_ id: String, in window: LoomHostWindow?, animated: Bool) { window.flatMap(host)?.cancel(id, animated: animated) }

    @_spi(LoomDesktop) public static func notifyChanged() {
        NotificationCenter.default.post(name: didChangeNotification, object: nil)
    }

    @discardableResult
    public static func launch(_ launch: LoomFlightLaunch, in window: LoomHostWindow, keepingLandings: Bool = false) -> Bool {
        self.launch(launch, in: window, concealsElement: nil, keepingLandings: keepingLandings)
    }

    static func launch(_ launch: LoomFlightLaunch, in window: LoomHostWindow, concealsElement: Element?, keepingLandings: Bool = false) -> Bool {
        guard let host = host(window) else { return false }
        if keepingLandings, let page = host as? LoomPageFlightHost { page.cancelPending(launch.id, animated: false) }
        else if !keepingLandings || host.isPending(launch.id) { host.cancel(launch.id, animated: false) }
        guard !reduceMotion(), launch.isVisible else { return false }
        let known = host is LoomPageFlightHost ? [] : LoomView.flightViews(in: window).flatMap { LoomFlightWeakElement.targets(of: launch.id, in: $0.runtime.pageSession, root: $0.runtime.root) }
        return host.launch(launch, known: known, concealsElement: concealsElement)
    }
}

public extension LoomView {
    @discardableResult
    func launchFlight(_ id: String, snapshot: LoomPixelImage? = nil, snapshotFrame: CGRect? = nil, anchors: [String: CGPoint] = [:],
                      parks: Bool = false, timeout: Double = 1, drop: LoomFlightDrop = .fade, conceals: Bool = false) -> Bool {
        guard let window, let (source, local, layer, picture) = flightSource(id, capture: snapshot == nil && !LoomFlights.reduceMotion()) else { return false }
        let frame = convert(local, to: nil)
        let launch = LoomFlightLaunch(id: id, frame: frame, cornerRadius: source.style.cornerRadius, snapshot: snapshot ?? picture,
                                      snapshotFrame: snapshotFrame.map { convert($0, to: nil) },
                                      anchors: anchors.mapValues { convert($0, to: nil) }, parks: parks, timeout: timeout,
                                      drop: drop, conceals: conceals ? layer : nil)
        return LoomFlights.launch(launch, in: window, concealsElement: conceals ? source : nil)
    }
}
