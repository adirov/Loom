import Foundation
import LoomCore

typealias LoomPaging = LoomPagingState

final class LoomViewPaging {
    var gesture = LoomPaging()
    weak var pager: Element?
    func reset() { gesture.reset(); pager = nil }
}

protocol PagerStage: AnyObject {
    var inputPage: LoomInputPage? { get }
    var runtime: LoomRuntime { get }
    var paging: LoomViewPaging { get }
    var revealedElement: Element? { get }
    func hit(_ e: Element, _ p: CGPoint, _ match: (Element) -> Bool) -> (Element, CGPoint)?
    func drawnContains(_ e: Element, _ p: CGPoint) -> Bool
    func rect(of e: Element) -> CGRect
    func isRendered(_ element: Element) -> Bool
    func holdsLayout(in page: Element) -> Bool
    func layOutHeldChanges()
    func updateNow()
    func applyScroll(_ pager: Element)
    func endGlide(of pager: Element) -> CGFloat?
}

extension LoomView: PagerStage {
    public var pagerBlocksSwipeBack: Bool {
        #if os(macOS) && !LOOM_PORTABLE
        if let blocked = rustPage?.pagerBlocksSwipeBack() { return blocked }
        #endif
        return runtime.hasPagers && runtime.root.holdsTurnedPager(isRendered: isRendered)
    }
    public func ownsHorizontalSwipe(atWindowPoint windowPoint: CGPoint, edgeZone: (CGFloat) -> CGFloat) -> Bool {
        let p = convert(windowPoint, from: nil)
        #if os(macOS) && !LOOM_PORTABLE
        if let owned = rustPage?.ownsHorizontalSwipe(at: p, revealIsOpen: isRevealActive, edgeZone: edgeZone) { return owned }
        #endif
        return holdsHorizontalSwipe(revealIsOpen: isRevealActive, scrollsTitles: scrollsTitles, edgeZone: edgeZone) { hit(runtime.root, p, $0) }
    }

    public func pagerWheel(_ event: LoomInputEvent) -> Bool {
        #if LOOM_PORTABLE
        if runtime.hasPagers { updateIfPending() }
        #endif
        return pagerScrollWheel(event, at: convert(event.locationInWindow, from: nil))
    }

    func holdsLayout(in page: Element) -> Bool {
        #if LOOM_NO_SWIFT_ENGINE
        return page.awaitsLayout
        #else
        return layoutEngine.holdsLayout(in: page)
        #endif
    }
}

extension PagerStage {
    var inputPage: LoomInputPage? { nil }
    func pagerScrollWheel(_ event: LoomInputEvent, at p: CGPoint) -> Bool {
        guard runtime.hasPagers else { return false }
        if event.eventPhase.contains(.began) || event.eventPhase.contains(.mayBegin) {
            if let inputPage { paging.pager = inputPage.pager(at: p) }
            else { paging.pager = hit(runtime.root, p) { $0.isPager && $0.pageCount > 1 }?.0 }
        }
        let target = paging.pager
        let sign: CGFloat = target?.rightToLeft == true ? -1 : 1
        let (consumed, step) = paging.gesture.handle(event, inverted: LoomView.isScrollInverted) { delta in
            guard let e = target else { return false }
            return canBeginPaging(e, towards: delta * sign, at: p)
        }
        guard let e = target else { return consumed }
        switch step {
        case .none: break
        case let .begin(delta):
            paging.gesture.selectedAtStart = e.selectedPage
            if let x = endGlide(of: e) { catchPager(e, at: x) }
            trackPager(e, CGFloat(delta) * sign)
        case let .track(delta): trackPager(e, CGFloat(delta) * sign)
        case .cancel:
            paging.gesture.selectedAtStart = nil
            settlePager(e, to: e.selectedPage)
        case let .release(velocity):
            let target = paging.gesture.releaseTarget(
                selected: e.selectedPage, count: e.pageCount, disabled: e.style.disabled,
                offset: e.pagerOffset, width: e.pageWidth, velocity: CGFloat(velocity) * sign
            )
            settlePager(e, to: target)
        }
        return consumed
    }

    private func canBeginPaging(_ e: Element, towards delta: CGFloat, at p: CGPoint) -> Bool {
        guard !e.style.disabled, isRendered(e) else { return false }
        let neighbor = delta > 0 ? e.selectedPage - 1 : e.selectedPage + 1
        guard neighbor >= 0, neighbor < e.pageCount, drawnContains(e, p) else { return false }
        if case let .record(options)? = revealedElement?.style.reveal, options["edge"] != nil { return false }
        if runtime.hasBlocksPaging {
            if loomRustControls, let page = inputPage {
                if page.blocksPaging(p) { return false }
            } else if LoomWheelGuard.holdsPages(under: hit(runtime.root, p) { _ in true }?.0) { return false }
        }
        let blocker = hit(runtime.root, p) { x in
            (x.kind == .hscroll && !x.style.pager && x.contentSize.width > x.frame.width) || (!x.style.disabled && revealEdgeBlocksPaging(x, at: p)) || x.style.onSwipe != nil
        }?.0
        return !LoomWheelGuard.guards(blocker) { $0 === e }
    }

    func revealEdgeClaims(_ row: Element, _ options: LoomRecord, at p: CGPoint) -> Bool {
        LoomSwipeOptionLists.edgeClaims(options) {
            let frame = rect(of: row)
            return (p.x - frame.minX, frame.width)
        }
    }

    private func revealEdgeBlocksPaging(_ row: Element, at p: CGPoint) -> Bool {
        guard case let .record(options) = row.style.reveal else { return false }
        return revealEdgeClaims(row, options, at: p)
    }

    func catchPager(_ e: Element, at x: CGFloat) {
        e.pagerOffset = e.pagerOffset(showing: x)
        e.scrollOffset.x = x
        applyScroll(e)
    }

    func trackPager(_ e: Element, _ delta: CGFloat) {
        let width = e.pageWidth
        guard width > 0 else { return }
        let selected = e.selectedPage
        let pages = e.layoutChildren
        guard !pages.isEmpty else { return }
        let offset = CGFloat(LoomPagingState.offset(e.pagerOffset, adding: delta, selected: selected, count: pages.count, width: width))
        if let neighbor = LoomPagingState.neighbor(of: selected, offset: offset) {
            let page = pages[neighbor]
            if e.pagerKeep != neighbor {
                e.keepPage(neighbor, in: inputPage)
                if inputPage == nil, page.resizeDeferred { page.invalidateLayout() }
                if inputPage == nil, page.awaitsLayout || holdsLayout(in: page) {
                    layOutHeldChanges()
                    if e.selectedPage == selected, e.pageCount == pages.count { e.pagerOffset = offset }
                    if !isRendered(page) { applyScroll(e) }
                    return
                }
            }
            if !isRendered(page) {
                e.pagerOffset = offset
                applyScroll(e)
                return
            }
        }
        e.placePager(offset: offset, width: width)
        applyScroll(e)
        firePage(e, position: e.pagerPosition(width: width), animated: false)
    }

    private func settlePager(_ e: Element, to target: Int) {
        let width = e.pageWidth
        let selected = e.selectedPage
        let from = e.scrollOffset.x
        e.pagerOffset = 0
        e.revealAnimationFrom = from
        if target != selected {
            #if LOOM_PORTABLE
            runtime.write(.int(target), to: e, directInput: true)
            #else
            runtime.write(.int(target), to: e)
            #endif
            firePage(e, position: CGFloat(target), animated: true, flush: false)
            updateNow()
            if e.selectedPage == target { return }
            firePage(e, position: CGFloat(e.selectedPage), animated: true)
        } else {
            firePage(e, position: CGFloat(selected), animated: true)
        }
        let rest = e.pagerRest(page: e.selectedPage, width: width)
        if rest == from {
            e.revealAnimationFrom = .nan
            pagerSettled(e)
            return
        }
        e.scrollOffset.x = rest
        applyScroll(e)
    }

    func pagerSettled(_ e: Element) {
        if paging.gesture.isPaging, paging.pager === e { return }
        releasePages(of: e)
    }

    func releasePages(of e: Element) {
        guard e.pagerKeep >= 0 else { return }
        e.keepPage(-1, in: inputPage)
        applyScroll(e)
    }

    func endPaging() {
        let e = paging.pager
        paging.reset()
        guard let e, e.isTurningPages else { return }
        _ = endGlide(of: e)
        restPager(e)
    }

    func restPager(_ e: Element) {
        e.revealAnimationFrom = .nan
        e.pagerOffset = 0
        e.scrollOffset.x = e.pagerRest
        e.keepPage(-1, in: inputPage)
        applyScroll(e)
        firePage(e, position: CGFloat(e.selectedPage), animated: false)
    }

    private func firePage(_ e: Element, position: CGFloat, animated: Bool, flush: Bool = true) {
        guard e.style.onPage != nil else { return }
        runtime.reportPage(of: e, position: position, animated: animated)
        if flush, runtime.hasPendingChanges { updateNow() }
    }
}

extension Element {
    var isTurningPages: Bool { pagerOffset != 0 || pagerKeep >= 0 }

    func holdsTurnedPager(isRendered: (Element) -> Bool) -> Bool {
        guard !style.hidden else { return false }
        return isPager && !style.disabled && selectedPage > 0 && isRendered(self) || children.contains { $0.holdsTurnedPager(isRendered: isRendered) }
    }

    fileprivate func keepPage(_ page: Int, in host: LoomInputPage?) {
        host?.keepPage(page, in: self)
        pagerKeep = page
        touchPageContainers()
    }

    private func touchPageContainers() {
        for c in children where c.kind.isTransparent {
            c.touched = true
            c.touchPageContainers()
        }
    }
}

func holdsHorizontalSwipe(revealIsOpen: Bool, scrollsTitles: ((Element) -> Bool)?, edgeZone: (CGFloat) -> CGFloat, hit: ((Element) -> Bool) -> (Element, CGPoint)?) -> Bool {
    if revealIsOpen || hit({ $0.kind == .hscroll && !$0.style.pager && $0.contentSize.width > $0.frame.width }) != nil { return true }
    if let scrollsTitles, hit(scrollsTitles) != nil { return true }
    guard let (row, local) = hit({ $0.style.reveal != .null }) else { return false }
    let zone = edgeZone(row.frame.width)
    return local.x <= zone || local.x >= row.frame.width - zone
}
