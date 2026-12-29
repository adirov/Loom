import CLoomHost
import Foundation
import LoomCore

extension Screen: DocumentEventHost {
    public var documentEventTime: Double { clock.now }

    public func updateNow() {
        layoutChanges()
        loom_host_redraw()
    }

    func scrollLive(_ step: ScrollStep, on e: Element, precise: Bool, fromPage: Bool = false) {
        userScrolled()
        guard step.axis == .vertical, e.kind == .scroll, followsLiveScroll else { return apply(step, to: e) }
        var step = step
        if documentLiveScroll !== e || liveScrollIsGesture != precise {
            let start = e.scrollOffset.y
            endLiveScroll()
            liveScrollIsGesture = precise
            reportLiveScroll(e, started: true)
            let offset = step.newOffset + (fromPage ? 0 : Double(e.scrollOffset.y - start))
            step = ScrollStep(targetID: step.targetID, axis: step.axis, newOffset: Double(e.clampedScrollOffset(CGFloat(offset))), consumed: step.consumed)
        }
        apply(step, to: e, fromAction: fromPage)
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
