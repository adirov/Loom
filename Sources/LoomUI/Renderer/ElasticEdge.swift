import CLoomHost
import Foundation
import LoomCore

struct ElasticEdge {
    static let longestHold = 2.0
    static let smallestPull = 0.01

    private(set) weak var element: Element?
    let point: CGPoint
    var cancel: () -> Void = {}
    var stretch = LoomScrollStretch()

    init(_ element: Element, at point: CGPoint) { (self.element, self.point) = (element, point) }
    var isHeld: Bool { !stretch.isSettling }
}

extension Screen {
    private func track(_ e: Element) -> LoomScrollStretch.Track { .init(e, bounces: hostBounces) }

    func pullEdge(_ p: CGPoint, dx: Double, dy: Double) -> Bool {
        if nested.values.contains(where: { $0.pullEdge($0.local(p), dx: dx, dy: dy) }) { return true }
        stepEdge()
        guard var edge = elasticEdge, let e = edge.element, fieldIsVisible(e), edge.stretch.isPlaced(in: e),
              case let (along, across) = e.kind == .hscroll ? (dx, dy) : (dy, dx), edge.isHeld || abs(along) > abs(across) && !scrollRouter.isClaimed(at: clock.now) && hit(p, { $0 === e }) != nil else { return false }
        scrollRouter.lockedAxis = ScrollAxis(e)
        scrollRouter.ownerID = String(describing: ObjectIdentifier(e))
        scrollRouter.lastEventTime = clock.now
        let start = e.scrollPosition, offset = edge.stretch.pull(from: start, by: CGFloat(along), along: track(e), scale: painter.scale)
        hold(edge, at: offset)
        if offset != start, e.overscroll == 0 { dropEdge() }
        hoverAfterScroll(p)
        return true
    }

    func stretchEdge(_ p: CGPoint, by delta: Double, along axis: ScrollAxis) {
        let owner = glideOwner
        if owner == nil, let child = wheelPath.screens.last ?? child(p) { return child.stretchEdge(child.local(p), by: delta, along: axis) }
        if owner == nil || owner?.kind == .page, parent != nil, stretchRustPage(p, by: delta, vertical: axis == .vertical) { return }
        guard owner == nil || owner?.kind == .scroll,
              let e = owner?.element ?? hit(p, { $0.isScrollArea && ScrollAxis($0) == axis })?.element ?? hit(p, { axis == .vertical && $0.kind == .scroll && $0.style.elastic != .none })?.element,
              ScrollAxis(e) == axis, track(e).stretches(e, by: CGFloat(delta)) else { return }
        dropEdge()
        var edge = ElasticEdge(e, at: p)
        let offset = edge.stretch.pull(from: e.scrollPosition, by: CGFloat(delta), along: track(e), scale: painter.scale)
        hold(edge, at: offset)
    }

    func takeEdge(_ e: Element, at p: CGPoint?) {
        dropEdge()
        hold(ElasticEdge(e, at: p ?? .zero), at: nil)
        if p == nil { releaseEdge() }
    }

    func bounceEdge(_ e: Element, at p: CGPoint, by delta: Double, since last: Double?) {
        guard !reducesMotion, track(e).stretches(e, by: CGFloat(delta)) else { return }
        dropEdge()
        var edge = ElasticEdge(e, at: p)
        edge.stretch.bounce(e, by: CGFloat(delta), since: last, at: clock.now, along: track(e), scale: painter.scale)
        elasticEdge = edge
        loom_host_redraw()
    }

    @discardableResult
    func releaseEdge(movedTo p: CGPoint? = nil, velocity: CGPoint = .zero) -> Bool {
        var released = false
        for child in nested.values where child.releaseEdge(movedTo: p.map(child.local), velocity: velocity) { released = true }
        guard var edge = elasticEdge, edge.isHeld, edge.point != p, let e = edge.element else { return released }
        edge.cancel()
        if reducesMotion {
            dropEdge()
        } else {
            edge.stretch.settle(from: e.scrollPosition, velocity: e.kind == .hscroll ? velocity.x : velocity.y, along: track(e), scale: painter.scale, at: clock.now)
            elasticEdge = edge
        }
        loom_host_redraw()
        return true
    }

    func stepEdge() {
        guard var edge = elasticEdge else { return }
        guard let e = edge.element, fieldIsVisible(e), edge.stretch.isPlaced(in: e), track(e).held(e.scrollPosition) == e.scrollPosition else { return dropEdge() }
        guard !edge.isHeld else { return }
        guard let offset = edge.stretch.settledOffset(of: e, at: clock.now) else { return dropEdge() }
        e.elasticOffsets = true
        apply(ScrollStep(to: offset, of: e), to: e)
        edge.stretch.place(in: e)
        elasticEdge = edge
        if edge.isHeld { dropEdge() }
    }

    private func hold(_ held: ElasticEdge, at offset: CGFloat?) {
        guard let e = held.element else { return }
        var edge = held
        edge.cancel()
        e.elasticOffsets = true
        if let offset { scrollLive(ScrollStep(to: offset, of: e), on: e, precise: true) }
        edge.stretch.place(in: e)
        edge.cancel = clock.schedule(Self.endsScrollAtRest ? scrollRouter.gestureTimeout : ElasticEdge.longestHold) { [weak self] in _ = self?.releaseEdge() }
        elasticEdge = edge
        loom_host_redraw()
    }

    private func dropEdge() {
        guard let edge = elasticEdge else { return }
        elasticEdge = nil
        edge.cancel()
        guard let e = edge.element else { return }
        e.elasticOffsets = false
        guard e.overscroll != 0, edge.stretch.isPlaced(in: e) else { return }
        apply(ScrollStep(to: e.clampedScrollOffset(e.scrollPosition), of: e), to: e)
    }
}

extension ScrollAxis {
    init(_ e: Element) { self = e.kind == .hscroll ? .horizontal : .vertical }
}

extension ScrollStep {
    init(to offset: CGFloat, of e: Element) {
        self.init(targetID: "", axis: ScrollAxis(e), newOffset: Double(offset), consumed: Double(offset - e.scrollPosition))
    }
}
