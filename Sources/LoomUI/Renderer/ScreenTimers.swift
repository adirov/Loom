import CLoomHost
import Foundation
import LoomCore

extension Screen {
    #if !LOOM_PORTABLE
    var shownSize: CGSize { size }
    #endif

    func sendMediaEvents() {
        for (e, event) in painter.mediaPlayers.takeEvents() { if let action = e.style.onChange { runtime.perform(action: action, on: e, arguments: [event]) } }
    }

    var keepsTimers: Bool { runtime.keepsTimers }

    var isAttached: Bool {
        if RenderWindows.all.contains(where: { $0.screen === self }) { return true }
        guard let hosting, let root = hosting.parent.runtime.root else { return false }
        return (hosting.element === root || hosting.element.isDescendant(of: root)) && hosting.parent.isAttached
    }

    func timer(_ kind: LoomTimerKind, _ seconds: Double, _ fire: @escaping () -> Void) -> () -> Void {
        guard !playsFixture, !GlassHost.capturing else { return clock.timer(kind, seconds, fire) }
        defer { setBell() }
        return timers.timer(kind, seconds, fire)
    }

    func advanceTimers(to time: Double) {
        isRinging = true
        timers.worked = clock.worked
        timers.advance(to: time, with: clock)
        isRinging = false
        setBell()
    }

    private func setBell() {
        let due = timers.next
        guard due != bell?.due else { return }
        bell?.source.cancel()
        bell = due.map { due in
            let source = DispatchSource.makeTimerSource()
            source.schedule(deadline: .now() + max(due, timers.advanced + 1.0 / 60) - timers.now, leeway: .milliseconds(1))
            source.setEventHandler { [weak self] in
                DispatchQueue.main.async { self?.ring() }
                loom_host_signal()
            }
            source.resume()
            return (due, source)
        }
    }

    private func ring() {
        let root = frameRoot ?? self, window = RenderWindows.holding(root)
        window.perform {
            bell = nil
            if keepsTimers { return advanceTimers(to: timers.now) }
            if isDrawn(with: root) { window.isOccluded ? redraw() : advanceTimers(to: timers.now) }
        }
    }
}

public enum LeftTimers {
    private struct Timed {
        weak var screen: Screen?
        var wasAttached: Bool
    }

    private static var timed: [Timed] = []

    static func follow(_ screen: Screen) {
        timed.removeAll { $0.screen == nil || $0.screen === screen }
        if !screen.keepsTimers { timed.append(Timed(screen: screen, wasAttached: screen.isAttached)) }
    }

    public static func stop() {
        guard !timed.isEmpty else { return }
        timed = timed.compactMap { entry in
            guard let screen = entry.screen else { return nil }
            if screen.isAttached { return Timed(screen: screen, wasAttached: true) }
            guard entry.wasAttached else { return entry }
            screen.runtime.cancelScheduledActions()
            return nil
        }
    }
}
