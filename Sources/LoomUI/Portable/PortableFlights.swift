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
        if !keepingLandings || isPending(launch.id, in: window) { cancel(launch.id, in: window, animated: false) }
        guard !reduceMotion(), launch.isVisible else { return false }
        return host(window)?.launch(launch, known: knownTargets(of: launch.id, in: window), concealsElement: concealsElement) == true
    }

    static func knownTargets(of id: String, in window: LoomHostWindow) -> [LoomFlightWeakElement] {
        guard let root = (window as? LoomPlatformWindow)?.contentView else { return [] }
        var known: [LoomFlightWeakElement] = []
        var stack: [LoomHost] = [root]
        while let host = stack.popLast() {
            if let view = host as? LoomView, view.runtime.document.hasFlightTargets, let element = view.runtime.root {
                known += LoomFlightWeakElement.targets(of: id, in: element)
            }
            stack.append(contentsOf: host.childHosts)
        }
        return known
    }
}

public extension LoomView {
    @discardableResult
    func launchFlight(_ id: String, snapshot: LoomPixelImage? = nil, snapshotFrame: CGRect? = nil, anchors: [String: CGPoint] = [:],
                      parks: Bool = false, timeout: Double = 1, drop: LoomFlightDrop = .fade, conceals: Bool = false) -> Bool {
        guard let window, let root = runtime.root,
              let (source, local) = LoomFlightLaunch.prepare(id: id, in: root, isRendered: isRendered, localFrame: layoutFrame) else { return false }
        let frame = convert(local, to: nil)
        let image = snapshot ?? (LoomFlights.reduceMotion() ? nil : flightSnapshot(of: source, local: local))
        let launch = LoomFlightLaunch(id: id, frame: frame, cornerRadius: source.style.cornerRadius, snapshot: image,
                                      snapshotFrame: snapshotFrame.map { convert($0, to: nil) },
                                      anchors: anchors.mapValues { convert($0, to: nil) }, parks: parks, timeout: timeout,
                                      drop: drop, conceals: conceals ? source.renderObject as? LoomHostLayer : nil)
        return LoomFlights.launch(launch, in: window, concealsElement: conceals ? source : nil)
    }
}
