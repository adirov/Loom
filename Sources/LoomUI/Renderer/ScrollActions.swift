import CLoomBridge
import CLoomHost
import LoomCore
import LoomGeometry

final class ScrollActions {
    private struct Motion {
        weak var scroll: Element?, target: Element?
        let request: LoomScrollRequest
        var flight: LoomScrollFlight
        let isKeyed: Bool, sticksToBottom: Bool
    }

    private var motions: [ObjectIdentifier: Motion] = [:]
    private var requests: [(request: LoomScrollRequest, scroll: Element?)] = []

    func install(in libraries: LoomLibraries, for document: Document) -> LoomLibraries {
        guard document.functions.contains(where: { LoomScrollRequest.actions[$0] != nil }) else { return libraries }
        let result = LoomLibraries().merged(with: libraries)
        for (name, parse) in LoomScrollRequest.actions where document.functions.contains(name) {
            result.implementAction(name) { [weak self] args, _ in
                guard let self, let request = parse(args) else { return }
                self.requests.append((request, nil))
                loom_host_redraw()
            }
        }
        return result
    }

    var isIdle: Bool { motions.isEmpty && requests.isEmpty }
    var keptTargets: [Element] { motions.values.compactMap { $0.target } }

    func cancel(_ scroll: Element) {
        motions[ObjectIdentifier(scroll)] = nil
        requests.removeAll { $0.scroll === scroll }
    }

    func catchKeyed(_ scroll: Element) { if motions[ObjectIdentifier(scroll)]?.isKeyed == true { cancel(scroll) } }

    func glide(_ scroll: Element, to target: LoomScrollRequest.Target) {
        cancel(scroll)
        requests.append((LoomScrollRequest(id: scroll.style.id, target: target, animated: true), scroll))
    }

    func turn(_ e: Element, _ action: Access.Action, toPercent percent: Double, in screen: Screen) {
        let horizontal = e.kind == .hscroll, current = destination(of: e) ?? e.scrollPosition
        let target: CGFloat? = switch action {
        case .increment: e.scrollOffset(turning: horizontal ? .right : .down, from: current)
        case .decrement: e.scrollOffset(turning: horizontal ? .left : .up, from: current)
        case .edit: percent.isFinite ? e.scrollOffset(atPercent: percent) : nil
        default: nil
        }
        guard let target else { return }
        screen.painter.scrolled = (e, screen.clock.now)
        glide(e, to: .offset(e.clampedScrollOffset(target)))
    }

    func destination(of scroll: Element) -> CGFloat? {
        requests.last(where: { $0.scroll === scroll })?.request.destination(from: scroll)?.offset ?? motions[ObjectIdentifier(scroll)]?.flight.to
    }

    func way(of scroll: Element, from time: Double) -> [CGFloat] {
        guard let motion = motions[ObjectIdentifier(scroll)], motion.scroll === scroll else { return [] }
        return stride(from: time, to: motion.flight.end, by: 1.0 / 60).map(motion.flight.place) + [motion.flight.to]
    }

    func update(_ screen: Screen, session: LoomLayoutSession, time: Double) -> Bool {
        guard !isIdle else { return false }
        let pending = requests
        requests.removeAll()
        if !pending.isEmpty { screen.finishOpening() }
        #if LOOM_NO_SWIFT_ENGINE
        guard let page = session.runtime.pageSession, let handle = page.handle else { return false }
        func jump(_ name: String, _ kind: UInt8, _ anchor: String, _ value: CGFloat, _ animated: Bool) -> Bool {
            let id = Array(name.utf8), key = Array(anchor.utf8)
            return loom_scroll_enqueue(handle.id, id, id.count, kind, key, key.count, value, animated, true).taken
        }
        for (request, _) in pending where request.enqueue(jump) { page.dirty = true }
        return page.dirty
        #else
        let kept = session.keptElements
        defer { session.keptElements = kept }
        for (request, keyed) in pending {
            guard let target = request.resolveTarget(target: keyed, in: session.runtime, find: { id in session.runtime.root.flatMap { LoomInputLookup.element(id: id, in: $0) } }, onRealized: {
                session.keptElements.append($0)
                layOut($0, session, screen)
            }) else { continue }
            if target.hiddenPage != nil {
                session.keptElements.append(target)
                layOut(target, session, screen)
            }
            guard let destination = request.destination(from: target, goal: goal(target)), destination.offset.isFinite else { continue }
            let scroll = destination.scroll
            let current = scroll.scrollPosition, end = scroll.clampedScrollOffset(destination.offset)
            let animates = request.animated && !screen.reducesMotion && !scroll.isPager && screen.fieldIsVisible(target)
            if scroll.kind == .scroll, LoomScrollNavigationPlan.shouldIgnoreUnanimatedOverscroll(for: scroll, animated: animates, target: end) {
                if destination.sticksToBottom { scroll.sticksToBottom = true }
                continue
            }
            screen.endGlide()
            cancel(scroll)
            let moves = animates && current != end
            var from = current, to = end, endsAtBottom = false
            if !moves || scroll.kind == .scroll {
                screen.apply(ScrollStep(to: end, of: scroll), to: scroll, fromAction: true)
                settle(request, target, scroll, screen, session)
                if destination.sticksToBottom { scroll.sticksToBottom = true }
                to = scroll.scrollPosition
                guard moves, !LoomScrollNavigationPlan.isSettled(current, target: to) else { continue }
                let plan = LoomScrollNavigationPlan.plan(for: scroll, from: current, presented: current, to: to, now: time)
                (from, endsAtBottom) = (-plan.startPosition(far: plan.far), plan.isBottomTarget)
                screen.apply(ScrollStep(to: from, of: scroll), to: scroll, fromAction: true)
                if destination.sticksToBottom { scroll.sticksToBottom = true }
                screen.relayout()
            }
            motions[ObjectIdentifier(scroll)] = Motion(scroll: scroll, target: target, request: request,
                                                       flight: .init(to: to, shown: scroll.scrollPosition, endsAtBottom: endsAtBottom, parts: [(way: from - to, curve: LoomScrollFlight.curve(horizontal: scroll.kind == .hscroll), start: time)]),
                                                       isKeyed: keyed != nil, sticksToBottom: destination.sticksToBottom)
        }
        for (id, var motion) in motions {
            guard let scroll = motion.scroll, let target = motion.target,
                  target.style.id == motion.request.id, screen.fieldIsVisible(target) else {
                motions[id] = nil
                continue
            }
            let aim = target === scroll && motion.flight.endsAtBottom ? nil : revisedOffset(motion.request, target, scroll)
            if let aim { motion.flight.to = aim } else { motion.flight.follow(scroll, at: time) }
            let (offset, ends) = motion.flight.step(for: scroll, at: time, reducesMotion: screen.reducesMotion)
            screen.apply(ScrollStep(to: offset, of: scroll), to: scroll, fromAction: true)
            if motion.sticksToBottom { scroll.sticksToBottom = true }
            motion.flight.shown = scroll.scrollPosition
            if ends {
                motions[id] = nil
                settle(motion.request, target, scroll, screen, session)
            } else { motions[id] = motion }
        }
        if !motions.isEmpty { screen.relayout() }
        return !motions.isEmpty
        #endif
    }

    #if !LOOM_NO_SWIFT_ENGINE
    private func revisedOffset(_ request: LoomScrollRequest, _ target: Element, _ scroll: Element) -> CGFloat? {
        if case .offset = request.target { return nil }
        if case .by = request.target { return nil }
        guard let end = request.destination(from: target), end.scroll === scroll, end.offset.isFinite else { return nil }
        return scroll.clampedScrollOffset(end.offset)
    }

    private func settle(_ request: LoomScrollRequest, _ target: Element, _ scroll: Element, _ screen: Screen, _ session: LoomLayoutSession) {
        session.keptElements.append(target)
        layOut(target, session, screen)
        for _ in 0..<3 {
            guard let end = revisedOffset(request, target, scroll), abs(end - scroll.scrollPosition) > 0.5 else { break }
            screen.apply(ScrollStep(to: end, of: scroll), to: scroll, fromAction: true)
            layOut(target, session, screen)
        }
    }

    private func layOut(_ target: Element, _ session: LoomLayoutSession, _ screen: Screen) {
        let held = session.engine.holdsHiddenPages
        if target.hiddenPage != nil { session.engine.holdsHiddenPages = false }
        screen.relayout()
        session.engine.holdsHiddenPages = held
    }

    private func goal(_ scroll: Element) -> CGFloat? {
        guard let motion = motions[ObjectIdentifier(scroll)], motion.scroll === scroll,
              let target = motion.target, target.style.id == motion.request.id else { return nil }
        return revisedOffset(motion.request, target, scroll) ?? motion.flight.to
    }
    #endif
}
