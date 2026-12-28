#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

final class LoomViewScrolling {
    struct Move {
        weak var scroll: Element?
        var flight: LoomScrollFlight
        var asked: CGFloat
        var completions: [(Bool) -> Void] = []
        var reveal: LoomReveal?

        func finish(_ landed: Bool) {
            if !landed { reveal?.light?.cancel() }
            for completion in completions { completion(landed) }
        }
    }

    struct Watched {
        weak var element: Element?
        var offset: CGPoint?
    }

    var moves: [Move] = []
    var watched: [Watched] = []
    var generation = -1
    var isNotifying = false
    var placed: [Element] = []

    deinit {
        guard moves.contains(where: { !$0.completions.isEmpty }) else { return }
        let moves = moves
        DispatchQueue.main.async { for move in moves { move.finish(false) } }
    }

    func index(of element: Element) -> Int? {
        moves.firstIndex { $0.scroll === element }
    }

    func pause() -> [Move] {
        let paused = moves.filter { move in move.scroll.map { $0.scrollOffset.y == move.flight.shown } == true }
        moves.removeAll { move in paused.contains { $0.scroll === move.scroll } }
        return paused
    }

    func resume(_ paused: [Move], now: Double) {
        for var move in paused {
            guard let scroll = move.scroll, index(of: scroll) == nil else {
                move.finish(false)
                continue
            }
            let row = move.reveal?.target(in: scroll)?.offset
            move.flight.follow(scroll, aim: row, at: now)
            if row != nil { move.asked = move.flight.to }
            moves.append(move)
        }
    }
}

public extension LoomView {
    func animatedScrollOffset(of element: Element) -> CGFloat? {
        scrolling.index(of: element) != nil || isGliding(element) ? element.scrollOffset.y : nil
    }

    var displayRate: Int? { nil }
    func isGliding(_ element: Element) -> Bool { surface.isGliding(element) }
    func isScrollTouched(_ element: Element) -> Bool { window != nil && surface.isScrollTouched(element) }

    func scroll(_ element: Element, toOffset y: CGFloat, position: LoomScrollPosition? = nil, animated: Bool, duration: Double = 0.35, timing: LoomTiming? = nil, completion: ((Bool) -> Void)? = nil) {
        surface.wakeForReading()
        updateIfPending()
        let offset = LoomScrollNavigationPlan.clampedTarget(y, maxOffset: element.maxScrollOffset), animated = animated && duration > 0 && !LoomView.input.reducesMotion
        if position == nil, LoomScrollNavigationPlan.shouldIgnoreUnanimatedOverscroll(for: element, animated: animated, target: offset) { completion?(true); return }
        releaseHeldPositionForNavigation(element)
        surface.stopGlide(of: element)
        let from = element.scrollOffset.y, target = position.map { land($0, in: element) } ?? offset, active = scrolling.index(of: element)
        if animated, let index = active, scrolling.moves[index].flight.shown == from, scrolling.moves[index].flight.to == target {
            if let completion { scrolling.moves[index].completions.append(completion) }
            return
        }
        let replaced = active.map { scrolling.moves.remove(at: $0) }
        guard animated, !LoomScrollNavigationPlan.isSettled(from, target: target) else {
            show(element, at: target)
            replaced?.finish(false)
            return completion?(true) ?? ()
        }
        let curve = timing.map { LoomCurve.timed($0, duration: duration, delay: 0) } ?? LoomScrollNavigationPlan.spring(duration: duration)
        let viewport = element.frame.height
        let plan = LoomScrollNavigationPlan.plan(for: element, from: from, presented: from, to: target, replacing: replaced != nil, duration: duration, now: LoomHostMotion.now())
        show(element, at: target)
        layOutScrolled()
        let far = plan.resolvedAfterSettle(presentedOffset: from, settledOffset: element.scrollOffset.y, viewportHeight: viewport)
        fly(element, from: plan.startPosition(far: far), to: -target, asked: target, endsAtBottom: plan.isBottomTarget, curve: curve, completions: completion.map { [$0] } ?? [])
        replaced?.finish(false)
    }

    internal func fly(_ element: Element, from start: CGFloat, to end: CGFloat, asked: CGFloat? = nil, endsAtBottom: Bool, curve: LoomCurve, completions: [(Bool) -> Void] = []) {
        let displacement = LoomScrollNavigationPlan.displacement(from: start, to: end, contentsScale: window?.backingScaleFactor ?? LoomRevealRuntimePlan.defaultRasterScale)
        let target = element.scrollOffset.y
        show(element, at: element.clampedScrollOffset(target - displacement))
        play(.init(scroll: element, flight: .init(to: target, shown: element.scrollOffset.y, endsAtBottom: endsAtBottom,
                                                  parts: [(way: -displacement, curve: curve, start: LoomHostMotion.now())]), asked: asked ?? target, completions: completions))
    }

    internal func play(_ move: LoomViewScrolling.Move) {
        scrolling.moves.append(move)
        LoomHostMotion.requestFrame(in: window)
        if let scroll = move.scroll { landLater(scroll, at: move.flight.end) }
    }

    private func landLater(_ element: Element, at end: Double) {
        LoomHostMotion.later(LoomScrollNavigationPlan.flightRemaining(end: end, now: LoomHostMotion.now()) + LoomScrollNavigationPlan.trailPadding) { [weak self, weak element] in
            func flies() -> Bool { self?.scrolling.moves.contains { $0.scroll === element && abs($0.flight.end - end) < 0.001 } == true }
            guard let self, let element, flies() else { return }
            advanceMoves()
            if flies() { landLater(element, at: end) }
        }
    }

    internal func prepareScrollLookup() { updateIfPending() }

    func scrollFlight(of element: Element) -> (from: CGFloat, remaining: Double)? {
        guard let index = scrolling.index(of: element) else { return nil }
        let flight = scrolling.moves[index].flight
        guard flight.shown == element.scrollOffset.y else { return nil }
        return (flight.shown, LoomScrollNavigationPlan.flightRemaining(end: flight.end, now: LoomHostMotion.now()))
    }

    func visualScrollOffset(of element: Element) -> CGPoint { element.scrollOffset }
    func restingScrollOffset(of element: Element) -> CGFloat {
        guard let index = scrolling.index(of: element), scrolling.moves[index].flight.shown == element.scrollOffset.y else { return element.scrollOffset.y }
        return scrolling.moves[index].flight.to
    }

    func scrollByUser(_ element: Element, by dy: CGFloat) {
        cancelPendingMinimalReveal()
        surface.wakeForReading()
        if dy != 0 { preservePendingScroll(element) }
        surface.stopGlide(of: element)
        let stopped = scrolling.index(of: element).map { scrolling.moves.remove(at: $0) }
        releaseHeldPositionForNavigation(element)
        show(element, at: LoomScrollNavigationPlan.clampedTarget(element.scrollOffset.y + dy, maxOffset: element.maxScrollOffset))
        stopped?.finish(false)
    }

    internal func prepareScrollObservation() {
        surface.wakeForReading()
        (scrolling.watched, scrolling.generation) = ([], -1)
        if committed { watchScrolls() }
    }

    func userScrolled() { pendingReveal = nil }

    @_spi(LoomDesktop) func preservePendingScroll(_ element: Element) {
        guard !scrollObservers.entries.isEmpty,
              let index = scrolling.watched.firstIndex(where: { $0.element === element }),
              let offset = scrolling.watched[index].offset, offset != element.scrollOffset else { return }
        scrolling.watched[index].offset = nil
    }

    var observesLiveScroll: Bool { !scrollObservers.live.isEmpty }

    func liveScrolled(_ element: Element, started: Bool, gesture: Bool = true) {
        if started { releaseHeldPositionForNavigation(element) }
        notifyGestureObservers(element, started: started, gesture: gesture)
    }

    @_spi(LoomDesktop) var followsScroll: Bool { !mounted.isEmpty || !mountedLayers.isEmpty || !scrollObservers.entries.isEmpty }

    func advanceScrolling() {
        advanceMoves()
        reportScrolling()
        scrolling.placed.removeAll(keepingCapacity: true)
        if renderedTextState?.hasScrolled == true { dropRenderedText() }
        followScrolling()
    }

    internal var scrollsTitles: ((Element) -> Bool)? { surface.scrollsTitles }
    internal func layOutHeldChanges() { updateNow() }
    internal func applyScroll(_ pager: Element) { LoomHostMotion.requestFrame(in: window) }
    internal func endGlide(of pager: Element) -> CGFloat? {
        surface.stopGlide(of: pager)
        return pager.takeRevealAnimation() ?? pager.scrollOffset.x
    }

    func takesUnconsumedWheel(_ event: LoomInputEvent) -> Bool {
        guard onUnconsumedScrollWheel != nil, shouldScroll?(event) != false, !holdsWheel(event) else { return false }
        return passesWheel(event)
    }

    @_spi(LoomDesktop) func holdsWheel(_ event: LoomInputEvent) -> Bool {
        let bounces = event.hasPreciseScrollingDeltas && !event.eventPhase.isEmpty && scrollElasticity != .none
        return hosted.hit(convert(event.locationInWindow, from: nil)) { element in
            switch element.kind {
            case .scroll: element.contentSize.height > element.frame.height || (bounces && element.style.elastic != .none)
            case .hscroll: !element.isPager && element.contentSize.width > element.frame.width
                && element.takesStripWheel(dx: event.scrollingDeltaX, dy: event.scrollingDeltaY, precise: event.hasPreciseScrollingDeltas, phaseIsEmpty: event.eventPhase.isEmpty)
            default: false
            }
        } != nil
    }

    internal func dropScrolling() {
        releaseHeldPositionForNavigation()
        scrollIndex.reset()
        let moves = scrolling.moves
        (scrolling.moves, scrolling.watched, scrolling.generation) = ([], [], -1)
        for move in moves { move.finish(false) }
    }

    internal func show(_ element: Element, at y: CGFloat) {
        guard element.scrollOffset.y != y else { return }
        if !scrollObservers.entries.isEmpty { watchScrolls() }
        #if LOOM_NO_SWIFT_ENGINE
        if layoutEngine.presentsPlacement {
            var known: [ObjectIdentifier: [Value]] = [:]
            guard let path = runtime.pagePath(to: element, &known), var hit = presentedPage?.observe([.string("rowHandles"), .list([.list(path)])]),
                  hit.integer(8) != nil, let index = hit.count(), index != UInt32.max,
                  layoutEngine.placePage(runtime, in: frame.size, scrolls: [.list([.int(index), .double(y - element.scrollOffset.y)])]) else { return }
        } else { element.settleScroll(at: y) }
        #else
        element.settleScroll(at: y)
        #endif
        needsLayout = true
        LoomHostMotion.requestFrame(in: window)
        anchoredPopover?.refreshAnchor()
    }

    private func advanceMoves() {
        guard !scrolling.moves.isEmpty else { return }
        surface.wakeForReading()
        let now = LoomHostMotion.now()
        if hasPendingUpdate, scrolling.moves.contains(where: { now >= $0.flight.end }) { updateNow() }
        let moves = scrolling.moves
        scrolling.moves = []
        var ended: [(LoomViewScrolling.Move, Bool)] = []
        for var move in moves {
            guard let scroll = move.scroll, scroll.scrollOffset.y == move.flight.shown else {
                ended.append((move, false))
                continue
            }
            let (offset, done) = move.flight.step(for: scroll, at: now)
            show(scroll, at: offset)
            move.flight.shown = scroll.scrollOffset.y
            if move.reveal?.isMinimal == true { scrolling.placed.append(scroll) }
            if done {
                ended.append((move, LoomScrollNavigationPlan.isSettled(move.flight.shown, target: move.asked)))
            } else {
                scrolling.moves.append(move)
            }
        }
        if !scrolling.moves.isEmpty { LoomHostMotion.requestFrame(in: window) }
        for (move, finished) in ended { move.finish(finished) }
    }

    internal func watchScrolls() {
        guard scrolling.generation != runtime.scrollTargetGeneration else { return }
        scrolling.generation = runtime.scrollTargetGeneration
        var next: [LoomViewScrolling.Watched] = []
        let known = scrolling.watched
        runtime.root.forEachInSubtree { element in
            guard element.kind.isScroll else { return }
            next.append(known.first { $0.element === element } ?? .init(element: element, offset: element.scrollOffset))
        }
        scrolling.watched = next
    }

    internal func reportScrolling() {
        guard !scrollObservers.entries.isEmpty else { return }
        watchScrolls()
        var next = 0
        while next < scrolling.watched.count {
            let index = next
            next += 1
            guard let element = scrolling.watched[index].element, element.scrollOffset != scrolling.watched[index].offset else { continue }
            scrolling.watched[index].offset = element.scrollOffset
            let outer = (scrolling.isNotifying, isPlacingMinimalReveal)
            (scrolling.isNotifying, isPlacingMinimalReveal) = (true, outer.1 || scrolling.placed.contains { $0 === element })
            defer { (scrolling.isNotifying, isPlacingMinimalReveal) = outer }
            notifyScrollObservers(element)
        }
    }
}
#endif
