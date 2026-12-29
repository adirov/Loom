import CLoomHost
import Foundation
import LoomCore

extension Screen: DocumentEventHost {
    public var documentEventTime: Double { clock.now }

    public func updateNow() {
        layoutChanges()
        loom_host_redraw()
    }

    func scrollLive(_ offset: CGFloat, on e: Element, precise: Bool, fromPage: Bool = false) {
        userScrolled()
        guard e.kind == .scroll, followsLiveScroll else { return apply(offset, to: e) }
        var value = offset
        if documentLiveScroll !== e || liveScrollIsGesture != precise {
            let start = e.scrollOffset.y
            endLiveScroll()
            liveScrollIsGesture = precise
            reportLiveScroll(e, started: true)
            value = e.clampedScrollOffset(offset + (fromPage ? 0 : e.scrollOffset.y - start))
        }
        apply(value, to: e, fromAction: fromPage)
        reportLiveScrollStep(e)
        cancelLiveEnd()
        cancelLiveEnd = clock.schedule(precise ? scrollRouter.gestureTimeout : Self.wheelRest) { [weak self] in self?.liveScrollRests = true }
    }

    func endLiveScroll() {
        cancelLiveEnd()
        liveScrollRests = false
        followLiveScroll()
        layoutChanges()
        followLiveScroll()
        if let e = documentLiveScroll { reportLiveScroll(e, started: false) }
    }

    func followLiveScroll() { if let e = documentLiveScroll { reportLiveScrollStep(e, now: false) } }
}
