#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

typealias LoomRevealAim = (_ row: Element, _ scroll: Element) -> (offset: CGFloat, canAnimate: Bool)?

final class LoomReveal {
    let isMinimal: Bool
    var light: LoomRevealLight?
    private var row: Element
    private weak var view: LoomView?
    private let id: String
    private let aim: LoomRevealAim

    init(_ row: Element, id: String, in view: LoomView, isMinimal: Bool, aim: @escaping LoomRevealAim) {
        (self.row, self.id, self.view, self.isMinimal, self.aim) = (row, id, view, isMinimal, aim)
    }

    func target(in scroll: Element) -> (offset: CGFloat, canAnimate: Bool)? {
        guard let view, let row = view.revealed(id, known: row), LoomRevealFlashGeometry.scrollAncestor(row) === scroll else { return nil }
        self.row = row
        return view.placing(scroll, at: 0) { aim(row, scroll) }
    }
}

public final class LoomRevealLight {
    private weak var view: LoomView?
    private weak var row: Element?
    private let id: String
    private var isCancelled = false
    public let color: LoomColor
    public let start: Double

    init(_ row: Element, id: String, in view: LoomView, color: LoomColor, start: Double) {
        (self.row, self.id, self.view, self.color, self.start) = (row, id, view, color, start)
    }

    public func opacity(at time: Double) -> Double? { isCancelled ? nil : LoomRevealMotion.pulse(from: 0, at: time - start) }

    public func place() -> (host: Element, frame: CGRect)? {
        guard let view, let row = view.revealed(id, known: row) else { return nil }
        self.row = row
        return LoomRevealFlashGeometry.placement(row: row, scroll: LoomRevealFlashGeometry.scrollAncestor(row), boundsWidth: view.bounds.width, content: view.runtime.root,
                                                 absoluteFrame: LoomFocusTraversal.absoluteFrame, cardHost: { $0 }, scrollHost: { $0 })
    }

    func cancel() { isCancelled = true }
}

extension LoomView {
    var showsGlides: Bool { window != nil && !isHiddenOrHasHiddenAncestor && !LoomView.input.reducesMotion }

    func revealed(_ id: String, known: Element?) -> Element? {
        if let known, known.style.id == id, known === runtime.root || known.isDescendant(of: runtime.root) { return known }
        return element(id: id)
    }

    func placing<Result>(_ scroll: Element, at offset: CGFloat, _ body: () -> Result) -> Result {
        let shown = scroll.scrollOffset.y
        defer { scroll.scrollOffset.y = shown }
        scroll.scrollOffset.y = offset
        return body()
    }

    func light(_ row: Element, id: String, near: Bool?) {
        guard let color = LoomRevealRuntimePlan.lightColor(theme) else { return }
        let light = LoomRevealLight(row, id: id, in: self, color: color, start: LoomHostMotion.now() + (near.map(LoomRevealMotion.flashDelay) ?? 0))
        surface.lightUp(light)
        if near == false, let index = LoomRevealFlashGeometry.scrollAncestor(row).flatMap(scrolling.index) { scrolling.moves[index].reveal?.light = light }
    }

    @discardableResult
    func glide(to row: Element, id: String, in scroll: Element, animated: Bool = true, isMinimal: Bool = false, aim: @escaping LoomRevealAim) -> Bool? {
        defer { reportScrolling() }
        surface.stopGlide(of: scroll)
        let reveal = LoomReveal(row, id: id, in: self, isMinimal: isMinimal, aim: aim), index = scrolling.index(of: scroll)
        let shown = scroll.scrollOffset.y, left = restingScrollOffset(of: scroll), first = LoomHeldRow(firstShownIn: scroll, of: runtime)
        guard let goal = reveal.target(in: scroll), goal.offset != left else {
            index.map { scrolling.moves[$0].reveal?.light?.cancel() }
            return nil
        }
        let ended = index.map { scrolling.moves.remove(at: $0) }, running = ended?.flight.shown == shown ? ended?.flight.parts ?? [] : []
        defer { ended?.finish(false) }
        settle(scroll) { reveal.target(in: scroll)?.offset }

        let place = first?.place(in: scroll, of: runtime).map { $0.target ?? scroll.scrollOffset.y } ?? shown, from = abs(place - shown) > 0.01 ? place : shown
        func start() -> (offset: CGFloat, near: Bool)? {
            guard animated, showsGlides, let goal = reveal.target(in: scroll), goal.canAnimate else { return nil }
            return LoomMinimalRevealMath.animationStart(presentedOffset: from, target: goal.offset, viewportHeight: scroll.frame.height, maxScrollOffset: scroll.maxScrollOffset)
        }
        guard var begin = start() else { return nil }
        if begin.near {
            show(scroll, at: from)
        } else {
            settle(scroll) {
                begin = start() ?? begin
                return begin.offset
            }
        }
        let target = reveal.target(in: scroll)?.offset ?? goal.offset, now = LoomHostMotion.now()
        let position = LoomRevealRuntimePlan.startPosition(near: begin.near, currentPositionY: -(left + from - shown), fromOffset: begin.offset)
        let displacement = LoomScrollFlightTiming.revealDisplacement(from: position, target: target, scale: window?.backingScaleFactor ?? LoomRevealRuntimePlan.defaultRasterScale)
        var parts = begin.near ? running.filter { $0.start + $0.curve.duration > now } : []
        parts.append((way: -displacement, curve: LoomRevealMotion.curve(near: begin.near), start: now))
        play(.init(scroll: scroll, flight: .init(to: target, shown: scroll.scrollOffset.y, endsAtBottom: false, parts: parts), asked: target, reveal: reveal))
        return begin.near
    }

    private func settle(_ scroll: Element, at offset: () -> CGFloat?) {
        for _ in 0..<32 {
            guard let target = offset(), target != scroll.scrollOffset.y else { break }
            self.scroll(scroll, toOffset: target, animated: false)
            updateNow(preservingScrollOffsetOf: scroll)
        }
    }
}
#endif
