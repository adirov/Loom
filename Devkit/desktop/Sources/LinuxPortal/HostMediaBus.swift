import CLoomHost
import Foundation
import HostInput
import PlatformLinux
import PlatformServices

public final class HostMediaBus: MprisBus {
    public let supportsArtwork = true

    private static let lock = NSLock()
    static let calls = DispatchQueue(label: "loom.player")
    private static var connected: HostMediaBus?
    private static var stopped = false

    private let lock = NSLock()
    private let artworkFiles = MediaArtwork()
    private var registered = false
    private let observers = HostEventObservers<MprisEvent>()
    private weak var player: MprisMediaControls?

    init() {}

    public static func connect() -> HostMediaBus? {
        connect {
            loom_player_connect(
                { HostMediaBus.current?.position ?? 0 },
                { kind, value, track in HostMediaBus.current?.receive(kind, value: value, track: String(cString: track)) }
            )
        }
    }

    static func connect(using open: () -> Bool) -> HostMediaBus? {
        calls.sync {
            guard !stopped else { return nil }
            let bus = HostMediaBus()
            return lock.withLock {
                if let connected { return connected }
                guard open() else { return nil }
                connected = bus
                return bus
            }
        }
    }

    static func shutdown() {
        calls.sync {
            guard let bus = current else { return }
            stopped = true
            bus.withdrawOnQueue()
            lock.withLock { connected = nil }
        }
    }

    public func makeControls() -> MprisMediaControls {
        let controls = MprisMediaControls(bus: self)
        lock.withLock { player = controls }
        return controls
    }

    public func observe(_ handler: @escaping (MprisEvent) -> Void) -> PlatformObservation {
        observers.add(handler)
    }

    public func export(_ player: MprisPlayer, reply: @escaping (Bool) -> Void) {
        export(player, artwork: nil, reply: reply)
    }

    public func export(_ player: MprisPlayer, artwork: PlatformImage?, reply: @escaping (Bool) -> Void) {
        Self.calls.async {
            guard Self.current === self else {
                HostMainQueue.async { reply(false) }
                return
            }
            self.publish(player, artwork: artwork)
            let accepted = loom_player_register()
            if accepted { self.registered = true } else { self.withdrawOnQueue() }
            HostMainQueue.async { reply(accepted) }
        }
    }

    public func update(_ player: MprisPlayer, changed: Set<MprisProperty>) {
        update(player, artwork: nil, changed: changed)
    }

    public func update(_ player: MprisPlayer, artwork: PlatformImage?, changed: Set<MprisProperty>) {
        Self.calls.async {
            guard Self.current === self, self.registered else { return }
            self.publish(player, artwork: artwork)
        }
    }

    public func seeked(to position: Int64) {
        Self.calls.async {
            guard Self.current === self, self.registered else { return }
            loom_player_seeked(position)
        }
    }

    public func withdraw() {
        Self.calls.async { self.withdrawOnQueue() }
    }

    static var current: HostMediaBus? { lock.withLock { connected } }

    private var position: Int64 { lock.withLock { player }?.position ?? 0 }

    private func withdrawOnQueue() {
        if Self.current === self { loom_player_withdraw() }
        registered = false
        artworkFiles.clear()
    }

    private func publish(_ player: MprisPlayer, artwork: PlatformImage?) {
        let metadata = player.metadata
        artworkFiles.publish(artwork) { uri in
            metadata.artists.forEach { loom_player_artist($0) }
            loom_player_artwork(uri)
            loom_player_publish(player.status.rawValue, player.rate, metadata.trackID, metadata.length ?? -1, metadata.title, player.canGoNext, player.canGoPrevious, player.canSeek)
        }
    }

    func receive(_ kind: UInt32, value: Int64, track: String) {
        let event: MprisEvent = switch kind {
        case 0: .play
        case 1: .pause
        case 2: .playPause
        case 3: .stop
        case 4: .next
        case 5: .previous
        case 6: .seek(offset: value)
        case 7: .setPosition(trackID: track, position: value)
        default: .busLost
        }
        if event == .busLost {
            Self.lock.withLock {
                if Self.connected === self { Self.connected = nil }
            }
            Self.calls.async { self.withdrawOnQueue() }
        }
        HostMainQueue.async { self.observers.notify(event) }
    }
}
