import Foundation
import LoomCore
import LoomCoreAnimation

public final class Clock {
    private final class Entry {
        var due: Double
        let order: Int
        var work: (() -> Void)?

        init(_ due: Double, _ order: Int, _ work: @escaping () -> Void) {
            self.due = due
            self.order = order
            self.work = work
        }
    }

    private static let longestFrame = 0.1
    public var uptime: () -> Double = { Shot.uptime }
    public private(set) var advanced = 0.0
    private var advancedAt: Double?, origin: Double?
    @_spi(PixelProof) public func useRecordedTime() { (origin, uptime) = (0, { 0 }) }
    var usesRecordedTime: Bool { origin == 0 }
    var mediaOffset: Double { origin ?? started }
    var media: Double { mediaOffset + now }
    public var now: Double { advanced + (advancedAt.map { uptime() - $0 } ?? 0) }
    private var started: Double { max(1, uptime() - advanced) }
    private var entries: [Entry] = []
    private var order = 0
    let frames = LoomFrameClockRegistry()
    var worked: (() -> Void)?

    public init(like clock: Clock? = nil, runs: Bool = false) {
        if let clock { uptime = { clock.uptime() } }
        if runs { advance(to: 0) }
    }

    var next: Double? {
        entries.removeAll { $0.work == nil }
        return [entries.map(\.due).min(), frames.nextTick(after: advanced)].compactMap { $0 }.min()
    }

    @discardableResult
    public func schedule(_ delay: Double, _ work: @escaping () -> Void) -> () -> Void {
        let entry = add(at: now + max(0, delay), work)
        return { [weak entry] in entry?.work = nil }
    }

    private func add(at due: Double, _ work: @escaping () -> Void) -> Entry {
        order += 1
        let entry = Entry(due, order, work)
        entries.append(entry)
        return entry
    }

    func join(at time: Double) {
        if advancedAt == nil { entries.forEach { $0.due += time - advanced } }
    }

    func advance(to time: Double, resumingFrames: Bool = false, with root: Clock? = nil) {
        let time = max(advanced, time)
        if resumingFrames { frames.pause(for: time - advanced) }
        if let root, root !== self { join(at: time) }
        advanced = time
        advancedAt = uptime()
        if let root, root !== self { origin = root.mediaOffset } else if origin == nil { origin = started }
        let due = entries.filter { $0.due <= advanced }.sorted { ($0.due, $0.order) < ($1.due, $1.order) }
        entries.removeAll { $0.due <= advanced }
        frames.deliver(at: advanced, ordered: true)
        for entry in due { entry.work?() }
        if !due.isEmpty { worked?() }
    }

    public func install(in libraries: LoomLibraries, for document: Document) -> LoomLibraries {
        guard document.functions.contains("time.media") else { return libraries }
        let result = LoomLibraries().merged(with: libraries)
        result.implement("time.media") { [weak self] _ in self.map { .double($0.media) } ?? .null }
        return result
    }

    func timer(_ kind: LoomTimerKind, _ seconds: Double, _ fire: @escaping () -> Void) -> () -> Void {
        guard kind == .every else { return schedule(seconds, fire) }
        let interval = max(0.01, seconds)
        weak var next: Entry?
        var stopped = false
        func arm(at due: Double) {
            next = add(at: due) { [self] in
                let due = next?.due ?? due, late = now - due, passed = Int(late / interval) + 1
                arm(at: due + Double(passed) * interval)
                for _ in 0..<(late > Self.longestFrame ? 1 : passed) where !stopped { fire() }
            }
        }
        arm(at: now + interval)
        return {
            stopped = true
            next?.work = nil
        }
    }
}
