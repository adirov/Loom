import CLoomBridge
import Foundation
import LoomCore

final class ScrollBar {
    typealias Track = LoomScrollTrack

    private(set) weak var shown: Element?
    private(set) weak var held: Element?
    private(set) var isPressed = false
    private var grab: CGFloat = 0
    var pointer = CGPoint.zero
    var isFrozen = false

    struct Hits {
        private(set) var scroll: (element: Element, local: CGPoint)?
        private(set) var cover: Element?

        mutating func found(_ e: Element, _ local: CGPoint) -> Bool {
            if scroll == nil, ScrollBar.scrolls(e), e.maxScrollOffset > 0 { scroll = (e, local) }
            if cover == nil, scroll != nil || ScrollBar.covers(e) { cover = e }
            return scroll != nil
        }
    }

    var canShow: Bool {
        #if LOOM_ANDROID_DEMO
        return false
        #else
        return !isFrozen
        #endif
    }

    func target(at p: CGPoint, in screen: Screen) -> (element: Element, track: Track, at: CGPoint)? {
        canShow ? target(screen.barHits(at: p), in: screen) : nil
    }

    func target(_ hits: Hits, in screen: Screen) -> (element: Element, track: Track, at: CGPoint)? {
        guard let (e, at) = hits.scroll, let front = hits.cover, let track = Track(e), track.contains(at), !screen.isBusy(e), !screen.isBusy(front) else { return nil }
        return sequence(first: front, next: \.parent).contains { $0 === e } ? (e, track, at) : nil
    }

    static func scrolls(_ e: Element) -> Bool { e.kind == .scroll || e.kind == .tokenField && !e.style.disabled }

    static func style(for e: Element) -> LoomScrollIndicator.Style? { e.kind == .scroll ? LoomScrollIndicator.style : nil }

    static func covers(_ e: Element) -> Bool {
        let s = e.style
        return Screen.interactive(e) || e.kind == .media || s.onDrag != nil || s.background != nil || s.backdrop != .null || s.swallowsScroll
    }

    func show(_ e: Element?) -> Element? {
        guard shown !== e else { return nil }
        defer { shown = e }
        return shown
    }

    func press(at p: CGPoint, jumps: Bool, in screen: Screen) -> (element: Element, offset: CGFloat)? {
        release()
        guard let (e, track, at) = target(at: p, in: screen) else { return nil }
        let step = loom_bar_down(track.indicator(nil), at.y, 0, screen.painter.scale, jumps, e.pageDistance)
        (isPressed, pointer) = (true, p)
        if step.holds { (held, grab) = (e, step.grab) }
        return (e, step.scroll ? e.clampedScrollOffset(step.offset) : e.scrollOffset.y)
    }

    func offset(at y: CGFloat, scale: CGFloat) -> CGFloat? {
        guard let held, let track = Track(held) else { return nil }
        let offset = CGFloat(loom_bar_drag(track.indicator(nil), y, 0, scale, grab))
        return abs(offset - held.scrollOffset.y) > 0.01 ? offset : nil
    }

    func letGo() { held = nil }
    func release() { (held, isPressed, isFrozen) = (nil, false, false) }
}

extension LoomScrollTrack {
    init?(_ e: Element) {
        guard ScrollBar.scrolls(e), e.style.scrollIndicators else { return nil }
        self.init(e, style: ScrollBar.style(for: e), margin: e.kind == .tokenField ? 2 : 0, fixedWidths: e.kind == .tokenField ? (6, 8) : nil)
    }
}
