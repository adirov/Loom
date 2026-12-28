import CLoomHost
import Foundation
import LoomCore

struct Pulses {
    struct Pulse {
        let link: ElementLink
        let from: Double
        let start: Double

        func opacity(at time: Double) -> Double? { LoomRevealMotion.pulse(from: from, at: time - start) }
    }

    private var pulses: [Pulse] = []

    var isEmpty: Bool { pulses.isEmpty }

    var running: [(row: ElementLink, start: Double)] { pulses.map { ($0.link, $0.start) } }

    subscript(_ e: Element) -> Pulse? { pulses.first { $0.link.element === e } }

    mutating func begin(_ e: Element, from opacity: Double, at start: Double) {
        pulses.removeAll { $0.link.element === e }
        pulses.append(Pulse(link: e.link, from: opacity, start: start))
    }

    mutating func removeSettled(at time: Double) {
        pulses.removeAll { $0.link.element == nil || $0.opacity(at: time) == nil }
    }
}

extension Painter {
    func pulsed(_ e: Element) -> Double? {
        guard !pulses.isEmpty, let pulse = pulses[e], let opacity = pulse.opacity(at: time) else { return nil }
        again(max(1.0 / 60, pulse.start - time))
        return opacity
    }
}

#if LOOM_PORTABLE
extension Screen {
    public func pulse(_ element: Element, since: TimeInterval) {
        let now = clock.now, shown = painter.pulses[element]?.opacity(at: now) ?? painter.shown(element).look.opacity
        painter.pulses.begin(element, from: shown, at: now - LoomHostClock.now + since)
        loom_host_redraw()
    }
}
#endif
