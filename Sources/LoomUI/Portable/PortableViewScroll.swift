#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

final class LoomViewScrolling {
    struct Move {
        weak var scroll: Element?
        let from: CGFloat
        let to: CGFloat
        var shown: CGFloat
        let start: Double
        let duration: Double
        let progress: (Double) -> Double
        var completions: [(Bool) -> Void]

        func finish(_ landed: Bool) {
            for completion in completions { completion(landed) }
        }
    }

    struct Watched {
        weak var element: Element?
        var offset: CGPoint
    }

    struct Held {
        weak var scroll: Element?
        var row: LoomHeldRow
        var once = false
    }

    var moves: [Move] = []
    var held: [Held] = []
    var watched: [Watched] = []
    var generation = -1
    var observers: [LoomScrollObserverRegistry.Entry] = []
    var nextObserver = 0
    var isNotifying = false
    var ids = LoomScrollIndex()
    weak var live: Element?
    var liveObservers: [(id: Int, observer: (Element, Bool) -> Void)] = []

    deinit { for move in moves { move.finish(false) } }

    func index(of element: Element) -> Int? {
        moves.firstIndex { $0.scroll === element }
    }
}

public extension LoomView {
    static var interfaceRightToLeft: Bool { LoomNavigationStage.rightToLeft }

    func firstScroll() -> Element? {
        updateIfPending()
        func visit(_ element: Element) -> Element? {
            if element.kind == .scroll { return element }
            for child in element.children where element.hostsChosenAlternative(child) {
                if let scroll = visit(child) { return scroll }
            }
            return nil
        }
        return visit(runtime.root)
    }

    func overscroll(of element: Element) -> CGFloat { element.overscrollY }
    func animatedScrollOffset(of element: Element) -> CGFloat? { nil }
    var displayRate: Int? { nil }
    func isGliding(_ element: Element) -> Bool { surface.isGliding(element) }
    func isScrollTouched(_ element: Element) -> Bool { scrolling.live === element && !isGliding(element) }
    func scrollElement(id: String) -> Element? { scrolling.ids.scroll(id: id, in: runtime, committed: committed) }

    func scroll(_ element: Element, toOffset y: CGFloat, animated: Bool, duration: Double = 0.35, timing: LoomTiming? = nil, completion: ((Bool) -> Void)? = nil) {
        updateIfPending()
        release(element)
        let target = LoomScrollNavigationPlan.clampedTarget(y, maxOffset: element.maxScrollOffset), from = element.scrollOffset.y
        let active = scrolling.index(of: element)
        if animated, duration > 0, let index = active, scrolling.moves[index].shown == from, scrolling.moves[index].to == target {
            if let completion { scrolling.moves[index].completions.append(completion) }
            return
        }
        let replaced = active.map { scrolling.moves.remove(at: $0) }
        guard animated, duration > 0, !LoomScrollNavigationPlan.isSettled(from, target: target) else {
            show(element, at: target)
            replaced?.finish(false)
            return completion?(true) ?? ()
        }
        let curve = timing.map(LoomTimingCurve.init), spring = LoomScrollNavigationPlan.spring(duration: duration)
        scrolling.moves.append(LoomViewScrolling.Move(scroll: element, from: from, to: target, shown: from, start: LoomHostMotion.now(), duration: duration,
                                                      progress: { time in curve?.value(at: time / duration) ?? spring.progress(at: time) }, completions: completion.map { [$0] } ?? []))
        replaced?.finish(false)
        LoomHostMotion.requestFrame()
    }

    @discardableResult
    func scroll(id: String, toOffset y: CGFloat, animated: Bool, duration: Double = 0.35, timing: LoomTiming? = nil, completion: ((Bool) -> Void)? = nil) -> Bool {
        updateIfPending()
        guard let element = element(id: id), element.kind == .scroll else { return false }
        scroll(element, toOffset: y, animated: animated, duration: duration, timing: timing, completion: completion)
        return true
    }

    func scrollFlight(of element: Element) -> (from: CGFloat, remaining: Double)? {
        guard let index = scrolling.index(of: element) else { return nil }
        let move = scrolling.moves[index]
        guard move.shown == element.scrollOffset.y else { return nil }
        return (move.shown, LoomScrollNavigationPlan.flightRemaining(end: move.start + move.duration, now: LoomHostMotion.now()))
    }

    func visualScrollOffset(of element: Element) -> CGPoint { element.scrollOffset }

    func scroll(_ element: Element, by dy: CGFloat) { scrollByUser(element, by: dy) }

    func scrollByUser(_ element: Element, by dy: CGFloat) {
        cancelPendingMinimalReveal()
        surface.stopGlide(of: element)
        let stopped = scrolling.index(of: element).map { scrolling.moves.remove(at: $0) }
        release(element)
        show(element, at: LoomScrollNavigationPlan.clampedTarget(element.scrollOffset.y + dy, maxOffset: element.maxScrollOffset))
        stopped?.finish(false)
    }

    @discardableResult
    func addScrollObserver(strips: Bool = false, _ observer: @escaping (Element) -> Void) -> Int {
        if scrolling.observers.isEmpty {
            (scrolling.watched, scrolling.generation) = ([], -1)
            if committed { watchScrolls() }
        }
        return LoomScrollObserverRegistry.add(nextId: &scrolling.nextObserver, observers: &scrolling.observers, strips: strips, observer: observer)
    }

    @discardableResult
    func addLiveScrollObserver(_ observer: @escaping (Element, Bool) -> Void) -> Int {
        scrolling.nextObserver += 1
        scrolling.liveObservers.append((scrolling.nextObserver, observer))
        return scrolling.nextObserver
    }

    func removeLiveScrollObserver(_ id: Int) { scrolling.liveObservers.removeAll { $0.id == id } }

    func userScrolled() { pendingReveal = nil }

    var observesLiveScroll: Bool { !scrolling.liveObservers.isEmpty }

    func liveScrolled(_ element: Element, started: Bool) {
        if started { release(element) }
        scrolling.live = started ? element : nil
        for (_, observer) in scrolling.liveObservers { observer(element, started) }
    }

    func removeScrollObserver(_ id: Int) { LoomScrollObserverRegistry.remove(id: id, from: &scrolling.observers) }

    func advanceScrolling() {
        advanceMoves()
        reportScrolling()
        if renderedTextState?.hasScrolled == true { dropRenderedText() }
    }

    var pagerBlocksSwipeBack: Bool { runtime.hasPagers && runtime.root.holdsTurnedPager }

    func ownsHorizontalSwipe(atWindowPoint point: CGPoint, edgeZone: (CGFloat) -> CGFloat) -> Bool {
        let local = convert(point, from: nil)
        return holdsHorizontalSwipe(revealIsOpen: false, scrollsTitles: nil, edgeZone: edgeZone) { hosted.hit(local, where: $0).map { ($0.element, $0.local) } }
    }

    func takesUnconsumedWheel(_ event: LoomInputEvent) -> Bool {
        guard let onUnconsumedScrollWheel, shouldScroll?(event) != false, !holdsWheel(event) else { return false }
        return onUnconsumedScrollWheel(event)
    }

    private func holdsWheel(_ event: LoomInputEvent) -> Bool {
        let bounces = event.hasPreciseScrollingDeltas && !event.eventPhase.isEmpty && scrollElasticity != .none
        let isHorizontal = abs(event.scrollingDeltaX) > abs(event.scrollingDeltaY)
        return hosted.hit(convert(event.locationInWindow, from: nil)) { element in
            switch element.kind {
            case .scroll: element.contentSize.height > element.frame.height || (bounces && element.style.elastic != .none)
            case .hscroll: !element.isPager && element.contentSize.width > element.frame.width && (isHorizontal || !element.style.stripWheel)
            default: false
            }
        } != nil
    }

    internal func dropScrolling() {
        scrolling.held = []
        scrolling.ids.reset()
        let moves = scrolling.moves
        (scrolling.moves, scrolling.watched, scrolling.generation) = ([], [], -1)
        for move in moves { move.finish(false) }
    }

    private func release(_ element: Element) { scrolling.held.removeAll { $0.scroll === element } }

    private func show(_ element: Element, at y: CGFloat) {
        guard element.scrollOffset.y != y else { return }
        if !scrolling.observers.isEmpty { watchScrolls() }
        element.scrollOffset.y = y
        element.sticksToBottom = y >= element.maxScrollOffset - 0.5
        needsLayout = true
        LoomHostMotion.requestFrame()
    }

    private func advanceMoves() {
        guard !scrolling.moves.isEmpty else { return }
        let now = LoomHostMotion.now()
        if hasPendingUpdate, scrolling.moves.contains(where: { now - $0.start >= $0.duration }) { updateNow() }
        let moves = scrolling.moves
        scrolling.moves = []
        var ended: [(LoomViewScrolling.Move, Bool)] = []
        for var move in moves {
            guard let scroll = move.scroll, scroll.scrollOffset.y == move.shown else {
                ended.append((move, false))
                continue
            }
            let elapsed = max(0, now - move.start), done = elapsed >= move.duration
            show(scroll, at: min(max(0, done ? move.to : move.from + (move.to - move.from) * CGFloat(move.progress(elapsed))), scroll.maxScrollOffset))
            move.shown = scroll.scrollOffset.y
            if done {
                ended.append((move, LoomScrollNavigationPlan.isSettled(move.shown, target: move.to)))
            } else {
                scrolling.moves.append(move)
            }
        }
        if !scrolling.moves.isEmpty { LoomHostMotion.requestFrame() }
        for (move, finished) in ended { move.finish(finished) }
    }

    private func watchScrolls() {
        guard scrolling.generation != runtime.scrollTargetGeneration else { return }
        scrolling.generation = runtime.scrollTargetGeneration
        var next: [LoomViewScrolling.Watched] = []
        let known = scrolling.watched
        func watch(_ element: Element) {
            guard element.kind == .scroll || element.kind == .hscroll else { return }
            next.append(known.first { $0.element === element } ?? .init(element: element, offset: element.scrollOffset))
        }
        watch(runtime.root)
        runtime.root.forEachDescendant(watch)
        scrolling.watched = next
    }

    internal func reportScrolling() {
        guard !scrolling.observers.isEmpty else { return }
        watchScrolls()
        var next = 0
        while next < scrolling.watched.count {
            let index = next
            next += 1
            guard let element = scrolling.watched[index].element, element.scrollOffset != scrolling.watched[index].offset else { continue }
            scrolling.watched[index].offset = element.scrollOffset
            let outer = scrolling.isNotifying
            scrolling.isNotifying = true
            defer { scrolling.isNotifying = outer }
            for observer in scrolling.observers where element.kind == .scroll || observer.strips && !element.style.pager { observer.observer(element) }
        }
    }
}
#endif
