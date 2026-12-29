import CLoomHost
import Foundation
import HostInput
import PlatformLinux
import PlatformServices

public final class HostPortalBus: PortalBus, PortalWorkspaceBus, PortalLocationBus, PortalInhibitBus, PortalCameraBus, PortalAppearanceBus, PortalGlobalShortcutsBus, PortalMemoryBus, PortalNetworkBus, PortalProxyBus, PortalContrastBus, PortalScreenCastBus, @unchecked Sendable {
    private typealias Listeners<Value> = HostEventObservers<(handle: String, value: Value)>

    private static let lock = NSRecursiveLock()
    private static var connected: HostPortalBus?
    private static var current: HostPortalBus? { lock.withLock { connected } }

    private let lock = NSLock()
    private let sending = NSLock()
    private var name = ""
    private let replies = HostReplies<String?>()
    private var choosers: [UInt32: String] = [:]
    private let responses = Listeners<PortalFileChooserResponse>()
    private let answers = Listeners<UInt32>()
    private let places = Listeners<PortalLocationUpdate>()
    private let closures = Listeners<Void>()
    private let losses = HostObservers()
    private let readers = HostReplies<PortalAppearanceSnapshot?>()
    private let observers = HostEventObservers<PortalAppearanceSignal>()
    private let contrastObservers = HostObservers()
    private var hasHighContrast = false
    private let networkReaders = HostReplies<PortalNetworkStatus?>()
    private let networkObservers = HostObservers()
    private let lookups = HostReplies<PortalProxyReply>()
    private var proxies: [UInt32: [String]] = [:]
    private let screenCastReaders = HostReplies<UInt32?>()
    private let bindings = Listeners<PortalShortcutResponse>()
    private let signals = HostEventObservers<PortalShortcutSignal>()
    private let warnings = HostEventObservers<UInt8>()
    private var uris: [String] = []
    private var shortcuts: [PortalBoundShortcut] = []
    private var answer: (session: String?, shortcuts: [PortalBoundShortcut]?)
    private var isConnected = false

    init() {}

    public static func connect() -> HostPortalBus? {
        lock.withLock {
            if let connected { return connected.lock.withLock({ connected.isConnected }) ? connected : nil }
            let bus = HostPortalBus()
            connected = bus
            guard loom_portal_connect({ kind, id, code, text in
                HostPortalBus.current?.receive(kind, id: id, code: code, text: String(cString: text))
            }, { session, place in
                HostPortalBus.current?.places.notify((String(cString: session), PortalLocationUpdate(place)))
            }) else {
                connected = nil
                return nil
            }
            return bus
        }
    }

    public var uniqueName: String { lock.withLock { name } }
    public var observationCount: Int { responses.count + answers.count + places.count + closures.count + losses.count + bindings.count + signals.count }

    public func onResponse(handle: String, _ handler: @escaping (PortalFileChooserResponse) -> Void) -> PlatformObservation {
        listen(responses, handle, handler)
    }

    public func onResponse(handle: String, _ handler: @escaping (UInt32) -> Void) -> PlatformObservation {
        listen(answers, handle, handler)
    }

    public func onLocation(session: String, _ handler: @escaping (PortalLocationUpdate) -> Void) -> PlatformObservation {
        listen(places, session, handler)
    }

    public func onSessionClosed(session: String, _ handler: @escaping () -> Void) -> PlatformObservation {
        listen(closures, session, handler)
    }

    public func onResponse(handle: String, _ handler: @escaping (PortalShortcutResponse) -> Void) -> PlatformObservation {
        listen(bindings, handle, handler)
    }

    public func onSignal(_ handler: @escaping (PortalShortcutSignal) -> Void) -> PlatformObservation {
        if let observation = lock.withLock({ isConnected ? signals.add(handler) : nil }) { return observation }
        handler(.serviceLost)
        return PlatformBlockObservation {}
    }

    public func onLowMemoryWarning(_ handler: @escaping (UInt8) -> Void) -> PlatformObservation {
        warnings.add(handler)
    }

    public func onServiceLoss(_ handler: @escaping () -> Void) -> PlatformObservation {
        if let observation = lock.withLock({ isConnected ? losses.add(handler) : nil }) { return observation }
        handler()
        return PlatformBlockObservation {}
    }

    public func send(_ request: PortalFileChooserRequest, reply: @escaping (String?) -> Void) {
        guard let id = expect(request, reply) else { return reply(nil) }
        sending.withLock {
            for (name, option) in request.options {
                switch option {
                case let .string(text): loom_portal_text(name, text)
                case let .flag(on): loom_portal_flag(name, on)
                case let .path(bytes): loom_portal_path(name, String(decoding: bytes.prefix { $0 != 0 }, as: UTF8.self))
                case let .filters(filters): filters.forEach(add)
                }
            }
            loom_portal_send(id, request.method.rawValue, request.parent, request.title)
        }
    }

    public func createSession(token: String, accuracy: UInt32, reply: @escaping (String?) -> Void) {
        guard let id = expect(reply) else { return reply(nil) }
        loom_portal_create_session(id, token, accuracy)
    }

    public func start(session: String, token: String, reply: @escaping (String?) -> Void) {
        guard let id = expect(reply) else { return reply(nil) }
        loom_portal_start_session(id, session, token)
    }

    public func inhibitIdle(token: String, reason: String, reply: @escaping (String?) -> Void) {
        guard let id = expect(reply) else { return reply(nil) }
        loom_portal_inhibit(id, token, reason)
    }

    public func accessCamera(token: String, reply: @escaping (String?) -> Void) {
        guard let id = expect(reply) else { return reply(nil) }
        loom_portal_access_camera(id, token)
    }

    public func makeGlobalShortcuts(sessionEvents: DesktopSessionEvents) -> PortalGlobalShortcuts {
        PortalGlobalShortcuts(bus: self, sessionEvents: sessionEvents, deliver: HostMainQueue.async)
    }

    public func createSession(token: String, sessionToken: String, reply: @escaping (String?) -> Void) {
        guard let id = expect(reply) else { return reply(nil) }
        loom_portal_create_shortcuts(id, token, sessionToken)
    }

    public func bind(session: String, shortcut: PortalShortcut, parent: String, token: String, reply: @escaping (String?) -> Void) {
        guard let id = expect(reply) else { return reply(nil) }
        loom_portal_bind_shortcut(id, session, shortcut.id, shortcut.description, shortcut.preferredTrigger ?? "", parent, token)
    }

    public func readNetworkStatus(_ reply: @escaping (PortalNetworkStatus?) -> Void) {
        guard let id = expectNetwork(reply) else { return reply(nil) }
        loom_portal_network(id) { id, known, available, metered, connectivity in
            guard let bus = HostPortalBus.current else { return }
            bus.networkReaders.answer(id, known ? PortalNetworkStatus(isAvailable: available, isMetered: metered, connectivity: connectivity) : nil)
            HostMainQueue.wake()
        }
    }

    func expectNetwork(_ reply: @escaping (PortalNetworkStatus?) -> Void) -> UInt32? {
        lock.withLock { isConnected ? networkReaders.add(reply) : nil }
    }

    var networkReaderCount: Int { networkReaders.count }

    public func availableSourceTypes(reply: @escaping (UInt32?) -> Void) {
        guard let id = expectScreenCast(reply) else { return reply(nil) }
        loom_portal_screencast(id) { id, known, types in
            guard let bus = HostPortalBus.current else { return }
            bus.screenCastReaders.answer(id, known ? types : nil)
            HostMainQueue.wake()
        }
    }

    func expectScreenCast(_ reply: @escaping (UInt32?) -> Void) -> UInt32? {
        lock.withLock { isConnected ? screenCastReaders.add(reply) : nil }
    }

    var screenCastReaderCount: Int { screenCastReaders.count }

    public func onNetworkChange(_ handler: @escaping () -> Void) -> PlatformObservation {
        guard loom_portal_network_observe({ HostPortalBus.current?.networkObservers.notify() }) else { return PlatformBlockObservation {} }
        return networkObservers.add(handler)
    }

    public func lookUpProxies(for uri: String, _ reply: @escaping @Sendable (PortalProxyReply) -> Void) {
        guard let id = expectProxies(reply) else { return reply(.failed) }
        loom_portal_proxies(id, uri)
    }

    func expectProxies(_ reply: @escaping @Sendable (PortalProxyReply) -> Void) -> UInt32? {
        lock.withLock { isConnected ? lookups.add(reply) : nil }
    }

    public func read(_ reply: @escaping (PortalAppearanceSnapshot?) -> Void) {
        guard let id = expectAppearance(reply) else { return reply(nil) }
        loom_portal_appearance(id) { id, found, appearance in
            guard let bus = HostPortalBus.current else { return }
            bus.finishAppearance(id: id, found: found, snapshot: found ? PortalAppearanceSnapshot(appearance) : nil, highContrast: appearance.high_contrast)
        }
    }

    func finishAppearance(id: UInt32, found: Bool, snapshot: PortalAppearanceSnapshot?, highContrast: Bool) {
        let finished: ((PortalAppearanceSnapshot?) -> Void, Bool)? = lock.withLock {
            guard isConnected, let reply = readers.remove(id) else { return nil }
            let contrast = found && highContrast
            let changed = hasHighContrast != contrast
            hasHighContrast = contrast
            return (reply, changed)
        }
        guard let (reply, changed) = finished else { return }
        if changed { contrastObservers.notify() }
        reply(found ? snapshot : nil)
    }

    func expectAppearance(_ reply: @escaping (PortalAppearanceSnapshot?) -> Void) -> UInt32? {
        lock.withLock { isConnected ? readers.add(reply) : nil }
    }

    var appearanceReaderCount: Int { readers.count }

    public func observe(_ handler: @escaping (PortalAppearanceSignal) -> Void) -> PlatformObservation {
        observers.add(handler)
    }

    public func close(handle: String) { loom_portal_close(handle) }
    public func close(request: String) { loom_portal_close(request) }
    public func close(session: String) { loom_portal_close_session(session) }

    public func openURI(_ uri: String) -> Bool { loom_portal_open_uri(uri) }
    public func openFile(_ path: String) -> Bool { loom_portal_open_file(path, false) }
    public func openDirectory(containing path: String) { _ = loom_portal_open_file(path, true) }
    public func showItems(_ uris: [String]) -> Bool { loom_portal_show_items(uris.joined(separator: "\n")) }

    private func add(_ filter: PortalFileFilter) {
        loom_portal_filter(filter.name)
        for rule in filter.rules {
            switch rule {
            case let .glob(pattern): loom_portal_rule(0, pattern)
            case let .mimeType(type): loom_portal_rule(1, type)
            }
        }
    }

    func expect(_ request: PortalFileChooserRequest, _ reply: @escaping (String?) -> Void) -> UInt32? {
        guard case let .string(token)? = request.options["handle_token"] else { return expect(reply) }
        let chooser = PortalFileChooserRequest.handlePath(sender: uniqueName, token: token)
        return lock.withLock {
            guard isConnected else { return nil }
            let id = replies.add(reply)
            choosers[id] = chooser
            return id
        }
    }

    private func expect(_ reply: @escaping (String?) -> Void) -> UInt32? {
        lock.withLock { isConnected ? replies.add(reply) : nil }
    }

    private func listen<Value>(_ listeners: Listeners<Value>, _ handle: String, _ handler: @escaping (Value) -> Void) -> PlatformObservation {
        listeners.add { if $0.handle == handle { handler($0.value) } }
    }

    private func takeShortcuts() -> [PortalBoundShortcut] {
        lock.withLock {
            defer { shortcuts = [] }
            return shortcuts
        }
    }

    var highContrast: Bool { lock.withLock { hasHighContrast } }

    func observeContrast(_ handler: @escaping () -> Void) -> PlatformObservation {
        contrastObservers.add(handler)
    }

    func follow(contrast: Bool) {
        let changed = lock.withLock {
            defer { hasHighContrast = contrast }
            return contrast != hasHighContrast
        }
        if changed { contrastObservers.notify() }
    }

    func receive(_ kind: UInt32, id: UInt32, code: UInt32, text: String) {
        switch kind {
        case 0:
            lock.withLock {
                name = text
                isConnected = true
            }
        case 1:
            let chooser = lock.withLock { choosers.removeValue(forKey: id) }
            guard code == 2, let chooser else { return replies.answer(id, code == 1 ? text : nil) }
            replies.answer(id, chooser)
            responses.notify((chooser, PortalFileChooserResponse(code: .max, uris: [])))
        case 2:
            lock.withLock { uris.append(text) }
        case 3:
            let uris = lock.withLock {
                defer { self.uris = [] }
                return self.uris
            }
            responses.notify((text, PortalFileChooserResponse(code: code, uris: uris)))
        case 5:
            let answer = lock.withLock {
                defer { self.answer = (nil, nil) }
                return self.answer
            }
            answers.notify((text, code))
            bindings.notify((text, PortalShortcutResponse(code: code, session: answer.session, shortcuts: answer.shortcuts)))
        case 6:
            closures.notify((text, ()))
            signals.notify(.closed(session: text))
        case 7:
            observers.notify(.changed)
        case 8:
            lock.withLock { shortcuts.append(PortalBoundShortcut(id: text, triggerDescription: nil)) }
        case 9:
            lock.withLock { shortcuts.popLast().map { shortcuts.append(PortalBoundShortcut(id: $0.id, triggerDescription: text)) } }
        case 10:
            let shortcuts = takeShortcuts()
            lock.withLock { answer = (text.isEmpty ? nil : text, code == 1 ? shortcuts : nil) }
        case 11:
            guard let id = takeShortcuts().first?.id else { return }
            signals.notify(code == 1 ? .activated(session: text, id: id) : .deactivated(session: text, id: id))
        case 12:
            signals.notify(.changed(session: text, shortcuts: takeShortcuts()))
        case 13:
            warnings.notify(UInt8(clamping: code))
        case 14:
            lock.withLock { proxies[id, default: []].append(text) }
        case 15:
            let found = lock.withLock { proxies.removeValue(forKey: id) ?? [] }
            lookups.answer(id, code == 0 ? .proxies(found) : code == 1 ? .missing : .failed)
        default:
            let (unanswered, pending, network, screenCast, appearance, contrastChanged) = lock.withLock {
                proxies = [:]
                uris = []
                shortcuts = []
                answer = (nil, nil)
                let pending = lookups.removeAll()
                let network = networkReaders.removeAll()
                let screenCast = screenCastReaders.removeAll()
                guard id == 1 else { return ([(String?) -> Void](), pending, network, screenCast, [(PortalAppearanceSnapshot?) -> Void](), false) }
                isConnected = false
                choosers = [:]
                let contrastChanged = hasHighContrast
                hasHighContrast = false
                return (replies.removeAll(), pending, network, screenCast, readers.removeAll(), contrastChanged)
            }
            pending.forEach { $0(.failed) }
            network.forEach { $0(nil) }
            screenCast.forEach { $0(nil) }
            if !network.isEmpty || !screenCast.isEmpty { HostMainQueue.wake() }
            losses.notify()
            signals.notify(.serviceLost)
            unanswered.forEach { $0(nil) }
            guard id == 1 else { return }
            appearance.forEach { $0(nil) }
            observers.notify(.invalidated)
            if contrastChanged { contrastObservers.notify() }
        }
    }
}

private extension PortalAppearanceSnapshot {
    init(_ appearance: LoomPortalAppearance) {
        self.init(colorScheme: Int(appearance.color_scheme),
                  accentColor: appearance.has_accent ? PortalRGB(red: appearance.red, green: appearance.green, blue: appearance.blue) : nil,
                  enableAnimations: !appearance.reduced_motion)
    }
}

private extension PortalLocationUpdate {
    init(_ place: LoomLocation) {
        self.init(latitude: place.latitude, longitude: place.longitude, altitude: place.altitude.measured, accuracy: place.accuracy,
                  speed: place.speed.measured, heading: place.heading.measured,
                  seconds: place.dated ? place.seconds : nil, microseconds: place.dated ? place.microseconds : nil)
    }
}

private extension LoomReading {
    var measured: Double? { known ? value : nil }
}
