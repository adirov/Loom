import CLoomBridge
import Foundation

package struct LoomScrollFlight {
    package typealias Part = (way: CGFloat, curve: LoomCurve, start: Double)

    package static let timing = LoomTiming.named("easeOut")

    package var to: CGFloat, shown: CGFloat
    package let endsAtBottom: Bool
    package private(set) var parts: [Part]

    package init(to: CGFloat, shown: CGFloat, endsAtBottom: Bool, parts: [Part]) {
        (self.to, self.shown, self.endsAtBottom, self.parts) = (to, shown, endsAtBottom, parts)
    }

    package static func curve(horizontal: Bool, duration: Double = LoomRevealMotion.duration) -> LoomCurve {
        horizontal ? LoomSlideMotion.curve(over: duration) : LoomScrollNavigationPlan.spring(duration: duration)
    }

    package var end: Double { parts.reduce(0) { max($0, $1.start + $1.curve.duration) } }
    package func place(at time: Double) -> CGFloat {
        parts.reduce(to) { $0 + $1.way * CGFloat(1 - $1.curve.progress(at: time - $1.start)) }
    }

    package func step(for scroll: Element, at time: Double, reducesMotion: Bool = false) -> (offset: CGFloat, done: Bool) {
        let done = reducesMotion || time >= end
        return (scroll.clampedScrollOffset(done ? to : place(at: time)), done)
    }

    package func destination(in scroll: Element, aim: CGFloat? = nil) -> CGFloat {
        if loomRustControls { return loom_scroll_destination(to, shown, scroll.scrollPosition, scroll.furthestScrollOffset, endsAtBottom, aim ?? 0, aim != nil) }
        if endsAtBottom, aim == nil { return scroll.furthestScrollOffset }
        return scroll.clampedScrollOffset(aim ?? to + (scroll.scrollPosition - shown))
    }

    package mutating func follow(_ scroll: Element, aim: CGFloat? = nil, at now: Double) {
        let next = destination(in: scroll, aim: aim), shift = scroll.scrollPosition - shown
        shown += shift
        if abs(next - to - shift) > (aim == nil ? 0.01 : LoomScrollNavigationPlan.settleTolerance) {
            let start = min(now, end), way = shown - next
            parts = [(way: abs(way) > 0.01 ? way : 0, curve: .timed(Self.timing, duration: end - start, delay: 0), start: start)]
        }
        to = next
    }
}
