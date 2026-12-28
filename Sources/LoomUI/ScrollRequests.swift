import Foundation
import LoomCore
import LoomGeometry

extension LoomView {
    static let installScrollLibrary: Void = {
        for (name, parse) in LoomScrollRequest.actions {
            LoomStandardLibrary.pluginActions[name] = { args, call in
                guard let view = call.origin as? LoomView, let request = parse(args) else { return }
                view.requestScroll(request)
            }
        }
    }()

    func requestScroll(_ request: LoomScrollRequest) { scrollRequests.append(request); loomRuntimeNeedsFlush(runtime) }

    func performScrollRequests() {
        guard !scrollRequests.isEmpty else { return }
        let requests = scrollRequests; scrollRequests.removeAll()
        if let page = rustPage, page.isLive {
            updateNow()
            for request in requests where !page.enqueue(request) { withSwiftScrollSync { performScroll(request) } }
            page.sync(.scroll); page.flushPendingSync(); return
        }
        withSwiftScrollSync {
            updateNow()
            for request in requests { performScroll(request) }
        }
    }

    private func performScroll(_ request: LoomScrollRequest) {
        guard let target = request.resolveTarget(in: runtime, find: { element(id: $0) }, onRealized: { _ in updateNow() }) else { return }
        #if !LOOM_NO_SWIFT_ENGINE
        if runtime.hasPagers, let page = target.hiddenPage, page.awaitsLayout || layoutEngine.holdsLayout(in: page) {
            layoutEngine.layOutHiddenPages(around: target) { layOutHeldChanges() }
        }
        #endif
        guard let destination = request.destination(from: target, frame: { absoluteFrame($0) }) else { return }
        scrollAxis(destination.scroll, to: destination.offset, animated: request.animated)
        if destination.sticksToBottom { destination.scroll.sticksToBottom = true }
    }

    func scrollAxis(_ scroll: Element, to offset: CGFloat, animated: Bool) {
        if scroll.kind == .hscroll {
            let current = scroll.scrollPosition, target = scroll.clampedScrollOffset(offset)
            if !rustScrollSurface && !scroll.isPager {
                if !animated { (scroll.renderObject as? ScrollLayer)?.cancelReveal() }
                else if target != current { scroll.revealAnimationFrom = visualScrollOffset(of: scroll).x }
            }
            self.scroll(scroll, byX: target - current)
        } else { self.scroll(scroll, toOffset: offset, animated: animated) }
    }
}
