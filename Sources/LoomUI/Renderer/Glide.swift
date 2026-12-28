import CLoomHost
import Foundation
import LoomCore

struct HostWheel {
    var dx = 0.0
    var dy = 0.0
    var precise = true
    var momentum: LoomEventPhase = []
    var touches: Bool { precise && momentum.isEmpty }
}

struct GlideOwner {
    enum Kind { case scroll, action, field, screen, titles, host, page }

    static let host = GlideOwner(.host), page = GlideOwner(.page)

    let kind: Kind
    private(set) weak var element: Element?
    private(set) weak var field: Field?
    private(set) weak var screen: Screen?
    var last: CGPoint?
    var time: Double?

    private init(_ kind: Kind) { self.kind = kind }

    init(_ element: Element, _ kind: Kind) { (self.element, self.kind) = (element, kind) }

    init(screen: Screen) { (self.screen, kind) = (screen, .screen) }

    init?(of id: String?, in elements: [String: Element], field: Field?) {
        if let field {
            (self.field, kind) = (field, .field)
        } else if let e = id.flatMap({ elements[$0] }), !e.isPager {
            (element, kind) = (e, e.kind == .segments ? .titles : .scroll)
        } else {
            return nil
        }
    }

    static func step(_ offset: Double, _ limit: Double, by delta: Double) -> (offset: Double, moves: Bool) {
        let wanted = offset - delta, reached = min(max(0, wanted), max(0, limit))
        return (reached, abs(wanted - reached) <= 1e-6)
    }
}

struct WheelPath {
    private struct Step { weak var screen: Screen? }

    weak var taker: Screen?
    weak var owner: Element?
    var holdsRust = false

    private var steps: [Step] = []
    private var last: (point: CGPoint, time: Double)?

    var capturesScroll: Bool { owner != nil || holdsRust || taker?.wheelPath.capturesScroll == true }

    var screens: [Screen] {
        get { steps.compactMap(\.screen) }
        set { steps = newValue.map { Step(screen: $0) } }
    }

    func continues(at p: CGPoint, _ time: Double, within timeout: Double) -> Bool {
        last.map { ($0.point == p || capturesScroll) && (0...timeout).contains(time - $0.time) } == true
    }

    mutating func follow(_ p: CGPoint, _ time: Double, within timeout: Double) {
        if !continues(at: p, time, within: timeout) { self = WheelPath() }
        last = (p, time)
    }
}

struct PageSwipe {
    private(set) weak var pager: Element?
    let width: CGFloat
    var state = LoomPagingState()
    var cancel: () -> Void = {}
    init(_ pager: Element, width: CGFloat) { (self.pager, self.width, state.selectedAtStart) = (pager, width, pager.selectedPage) }
}

extension Screen {
    public func cancelScroll() {
        Self.touchedScroll = nil
        endScrollGesture(.cancelled)
        releaseEdge()
        scrollRouter.reset()
        titleWheel = TitleWheel()
        endRustWheel(16)
        endGlide()
        endLiveScroll()
        painter.swipes.lift(cancelled: true)
        for id in Array(pageSwipes.keys) { settlePage(id, cancelled: true) }
        for child in nested.values { child.cancelScroll() }
    }

    func liftScroll(velocity: CGPoint = .zero) -> Bool {
        var lifted = endRustWheel(8, velocity: velocity)
        let pending = titleWheel.finish()
        for child in nested.values where child.lift() { lifted = true }
        if let pending {
            scroll(pending.point, dx: pending.dx, dy: pending.dy, precise: true, isHeldBack: true)
            endScrollGesture(.ended)
        }
        let pages = Array(pageSwipes.keys), still = glideOwner != nil && reducesMotion
        for id in pages { settlePage(id) }
        scrollRouter.reset()
        if still { glideOwner = nil }
        return lifted || still || !pages.isEmpty
    }

    var glideTarget: (element: Element, offset: CGFloat)? {
        #if LOOM_PORTABLE && !os(Android)
        if glideOwner?.kind == .page { return hostedPage?.glideTarget }
        #endif
        guard let element = glideOwner?.element else { return nil }
        return (element, element.scrollOffset.y)
    }

    public func glide(_ p: CGPoint, dx: Double, dy: Double) -> Bool {
        guard dx != 0 || dy != 0 else {
            endGlide()
            return false
        }
        announce(.wheel(dx: dx, dy: dy, precise: true, momentum: true), at: p)
        let moves = moveGlide(p, dx: dx, dy: dy)
        if moves {
            let started = glideOwner?.time == nil
            glideOwner?.last = p
            glideOwner?.time = clock.now
            if started, let e = glideTarget?.element { glideStarted(e) }
        } else {
            glideOwner = nil
        }
        return moves
    }

    func passesToHost(_ p: CGPoint, _ wheel: HostWheel) -> Bool {
        guard pageSwipes.isEmpty, hostWheel?(p, wheel) == true else { return false }
        glideOwner = wheel.precise ? .host : nil
        return true
    }

    func holdsWheel(_ child: Screen, at p: CGPoint) -> Bool {
        wheelPath.continues(at: p, clock.now, within: scrollRouter.gestureTimeout) && wheelPath.screens.contains { $0 === child }
    }

    func followsWheel(at p: CGPoint) -> Bool {
        wheelPath.continues(at: p, clock.now, within: scrollRouter.gestureTimeout) && !wheelPath.screens.isEmpty
    }

    func latchWheel(over under: Screen?, at p: CGPoint) {
        let path = wheelPath.screens.filter(isNested)
        let outside = wheelPath.taker.map { isNested($0) && $0.wheelPath.capturesScroll && !CGRect(origin: .zero, size: $0.size).contains($0.local(p)) } == true
        let isHeld = outside || under.map { sequence(first: $0) { $0.holdingScreen?() }.contains { screen in path.contains { $0 === screen } } } == true
        wheelPath.screens = isHeld ? path : []
        if !isHeld { wheelPath.taker = nil }
    }

    func passWheel(_ wheel: HostWheel, at p: CGPoint, below: ([Screen]) -> Screen?) -> Bool {
        var path = wheelPath.screens, asked = 0, waits = path.contains { $0 === wheelPath.taker }
        func next() -> Screen? {
            guard let last = path.last, !last.passesThroughNonInteractive else { return below(path) }
            return sequence(first: last) { $0.holdingScreen?() }.first { screen in !path.contains { $0 === screen } }
        }
        while let child = asked < path.count ? path[asked] : next() {
            if asked == path.count {
                path.append(child)
                wheelPath.screens = path
            }
            asked += 1
            if child === wheelPath.taker { waits = false }
            let local = child.local(p)
            child.scrollModifiers = scrollModifiers
            if child.hostTakesWheel?(local, wheel) == true || waits && child.refusesWheel?(local, wheel) == true { return true }
            let scrolls = !waits && child.scroll(local, dx: wheel.dx, dy: wheel.dy, precise: wheel.precise, modifiers: scrollModifiers)
            if scrolls || child.passesToHost(local, wheel) {
                wheelPath.taker = child
                glideOwner = GlideOwner(screen: child)
                return true
            }
            guard waits || child.passesThroughNonInteractive || child.declines(wheel, at: local) else { return false }
        }
        return false
    }

    private func declines(_ wheel: HostWheel, at p: CGPoint) -> Bool {
        pageSwipes.isEmpty && !scrollRouter.isLocked(at: clock.now) && declinesWheel?(p, wheel) == true
    }

    public func endGlide() {
        guard let owner = glideOwner else { return }
        glideOwner = nil
        if owner.kind == .screen { owner.screen?.endGlide() }
        if owner.kind == .host, let last = owner.last { _ = hostWheel?(last, HostWheel(momentum: .ended)) }
        guard owner.kind == .action, let last = owner.last, let e = owner.element else { return }
        _ = deliverScroll(to: e, at: last, dx: 0, dy: 0, timestamp: clock.now, precise: true, momentum: "ended", modifiers: Self.pointerModifiers(scrollModifiers))
    }

    static var endsScrollAtRest: Bool = {
        #if os(Linux)
        return false
        #else
        return true
        #endif
    }()

    static let wheelLineHeight = 40.0
    static let wheelNotchLines = 3.0

    func scrollView(_ found: Element?, at p: CGPoint, dx: Double, dy: Double, precise: Bool) -> Element? {
        if precise {
            gestures.scrollPoint = p
            cancelScrollEnd()
            if Self.endsScrollAtRest {
                cancelScrollEnd = clock.schedule(scrollRouter.gestureTimeout) { [weak self] in self?.endOwnScrollRoute(.ended) }
            }
        }
        let unit = precise ? 1 : Self.wheelLineHeight
        return routeScroll(at: p, phase: precise ? gestures.scroll.isResolved ? .changed : .began : [], dx: CGFloat(dx / unit), dy: CGFloat(dy / unit), timestamp: clock.now, precise: precise, modifiers: Self.pointerModifiers(scrollModifiers)) { found }
    }

    func endScrollGesture(_ phase: LoomEventPhase) {
        wheelPath = WheelPath()
        endWindowScroll(phase == .cancelled ? .cancelled : .ended)
        endScrollRoute(phase)
    }

    func endScrollRoute(_ phase: LoomEventPhase) {
        for child in nested.values { child.endScrollRoute(phase) }
        endOwnScrollRoute(phase)
    }

    private func endOwnScrollRoute(_ phase: LoomEventPhase) {
        guard gestures.scroll.isResolved else { return }
        cancelScrollEnd()
        _ = routeScroll(at: gestures.scrollPoint, phase: phase, dx: 0, dy: 0, timestamp: clock.now, precise: true, modifiers: Self.pointerModifiers(scrollModifiers)) { nil }
    }

    private func moveGlide(_ p: CGPoint, dx: Double, dy: Double) -> Bool {
        guard let owner = glideOwner, painter.menu == nil else { return false }
        tooltips.dismiss()
        if owner.kind == .screen {
            guard let child = owner.screen, nested.values.contains(where: { $0 === child }) else { return false }
            return child.glide(child.local(p), dx: dx, dy: dy)
        }
        if owner.kind == .host { return hostWheel?(p, HostWheel(dx: dx, dy: dy, momentum: owner.last == nil ? .began : .changed)) == true }
        #if LOOM_PORTABLE && !os(Android)
        if owner.kind == .page { return turnRustPage(p, dx: dx, dy: dy, precise: true, momentum: 4) == true }
        #endif
        if owner.kind == .field {
            guard let field = owner.field, field === painter.field, let e = field.element else { return false }
            let limit = FieldLayout(e, type, field: field, texts: painter.texts).overflow, step = GlideOwner.step(min(field.scroll, limit), limit, by: dy)
            field.scroll = step.offset
            hoverAfterScroll(p)
            return step.moves
        }
        if owner.kind == .action, drawsRustPage { wakeHostedPage() }
        guard let e = owner.element, fieldIsVisible(e) else { return false }
        if owner.kind == .action {
            guard deliverScroll(to: e, at: p, dx: CGFloat(dx), dy: CGFloat(dy), timestamp: clock.now, precise: true, momentum: owner.last == nil ? "began" : "changed", modifiers: Self.pointerModifiers(scrollModifiers)) else { return false }
            hoverAfterScroll(p)
            return true
        }
        if owner.kind == .titles {
            let offset = painter.strip(e).offset
            painter.scrollTitles(e, to: offset - CGFloat(e.rightToLeft ? -dx : dx))
            hoverAfterScroll(p)
            return painter.strip(e).offset != offset
        }
        guard e.kind == .hscroll || ScrollBar.scrolls(e) else { return false }
        let vertical = e.kind != .hscroll, wheel = !vertical && e.mapsVerticalWheelToStrip && dy != 0, delta = vertical || wheel ? dy : dx
        func reach() -> (offset: Double, moves: Bool) { GlideOwner.step(Double(e.scrollPosition), Double(e.furthestScrollOffset), by: delta) }
        var step = reach()
        if !step.moves, runtime.hasPendingChanges {
            layoutChanges()
            step = reach()
        }
        scrollLive(ScrollStep(to: CGFloat(step.offset), of: e), on: e, precise: true)
        if !wheel, !step.moves {
            endLiveScroll()
            bounceEdge(e, at: p, by: delta, since: owner.time)
        }
        hoverAfterScroll(p)
        return step.moves
    }

    func swipe(_ pager: Element, to x: CGFloat) {
        let width = pager.pageWidth
        guard width > 0 else { return }
        let id = ObjectIdentifier(pager), offset = max(-width, min(width, pager.pagerOffset(showing: x)))
        var swipe = pageSwipes[id] ?? PageSwipe(pager, width: width)
        swipe.cancel()
        swipe.state.record(delta: Double(offset - pager.pagerOffset), at: clock.now)
        swipe.cancel = clock.schedule(scrollRouter.gestureTimeout) { [weak self] in self?.settlePage(id) }
        pageSwipes[id] = swipe
        #if LOOM_PORTABLE && !os(Android)
        hostedPage?.holdPager(id)
        #endif
        pager.pagerKeep = LoomPagingState.neighbor(of: pager.selectedPage, offset: Double(offset)) ?? -1
        pager.placePager(offset: offset, width: width)
        runtime.reportPage(of: pager, position: pager.pagerPosition(width: width), animated: false)
    }

    private func settlePage(_ id: ObjectIdentifier, cancelled: Bool = false) {
        guard var swipe = pageSwipes.removeValue(forKey: id) else { return }
        swipe.cancel()
        guard let pager = swipe.pager, pager.parent != nil || pager === runtime.root else { return }
        let selected = pager.selectedPage
        let target = swipe.state.finish(selected: selected, count: pager.pageCount, disabled: pager.style.disabled, offset: pager.pagerOffset, width: swipe.width, at: clock.now)
        #if LOOM_PORTABLE && !os(Android)
        if hostedPage?.settle() == true, target == selected { hostedPage?.holdPager(id) }
        #endif
        (pager.revealAnimationFrom, pager.pagerOffset, pager.scrollOffset.x) = (pager.scrollOffset.x, 0, pager.pagerRest(page: selected, width: swipe.width))
        if cancelled { pager.pagerKeep = -1 }
        else if target != selected {
            runtime.write(.int(target), to: pager, directInput: true)
            relayout()
        }
        runtime.reportPage(of: pager, position: CGFloat(pager.selectedPage), animated: true)
        loom_host_redraw()
    }
}

extension Screen {
    public static var rollsWheel = false
    private static let rollPace = 20.0

    func turn(_ step: ScrollStep, on e: Element, at p: CGPoint) {
        guard Self.rollsWheel, !reducesMotion, step.axis == .vertical, e.kind == .scroll else { return scrollLive(step, on: e, precise: false) }
        let distance = step.newOffset - Double(e.scrollOffset.y)
        if let roll = wheelRoll, roll.element === e, roll.rest * distance > 0 { return wheelRoll = (e, p, distance + roll.rest, distance + roll.hidden, roll.speed, roll.time) }
        wheelRoll = (e, p, distance, distance, 0, clock.now - 1.0 / 60)
        rollWheel()
    }

    @discardableResult
    public func rollWheel() -> Bool {
        let innerRolls = nested.values.reduce(false) { $1.rollWheel() || $0 }
        guard let (e, p, rest, hidden, speed, time) = wheelRoll else { return innerRolls }
        guard fieldIsVisible(e) else { wheelRoll = nil; return innerRolls }
        let past = clock.now - time, bend = Self.rollPace * rest - speed, fade = exp(-Self.rollPace * past), left = (rest + bend * past) * fade
        let part = abs(left) < 1 ? hidden : hidden - (left * scale).rounded() / scale
        let step = GlideOwner.step(Double(e.scrollOffset.y), Double(e.maxScrollOffset), by: -part)
        if part != 0 {
            scrollLive(ScrollStep(to: CGFloat(step.offset), of: e), on: e, precise: false)
            hoverAfterScroll(p)
        }
        wheelRoll = abs(left) < 1 || part != 0 && !step.moves ? nil : (e, p, left, hidden - part, Self.rollPace * left - bend * fade, clock.now)
        return innerRolls || wheelRoll != nil
    }

    public func stopWheel() {
        wheelRoll = nil
        stopRustWheel()
        for child in nested.values { child.stopWheel() }
    }
}
