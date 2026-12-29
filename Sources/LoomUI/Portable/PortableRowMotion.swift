#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomCoreAnimation
import LoomNavigation

public final class LoomRowMotion {
    public typealias Policy = LoomRowMotionPolicy

    public let policy: Policy
    private var depth = 0
    private var captured: [AnyHashable: LoomRowCapture] = [:]
    private var ghosts: [AnyHashable: (drawn: AnyObject?, hosted: SimpleLayer?)] = [:]
    private var fading: [AnyHashable: SimpleLayer] = [:]
    private var pending = LoomRowMotionPlan()
    private var drawnGhostUntil = -Double.infinity

    public init(policy: Policy) { self.policy = policy }

    public var isActive: Bool { depth > 0 }

    public func begin(view: LoomView?, removing: Set<AnyHashable> = [], reshaping: Set<AnyHashable> = [], rows: () -> [AnyHashable: Element]) {
        depth += 1
        guard depth == 1 else { return }
        forget()
        guard let view, view.window != nil else { return }
        LoomHostMotion.timeline.advance(to: LoomHostMotion.now())
        let rows = rows().filter { !LoomRowMotionRuntimePlan.isRowLifted($0.value, isLifted: view.isLifted) }
        captured = Dictionary(uniqueKeysWithValues: rows.map { id, row in (id, view.rowCapture(of: row, reshapes: reshaping.contains(id))) })
        guard !removing.isEmpty else { return }
        let raised = view.raisedLayers(in: rows)
        for id in removing {
            guard let row = rows[id] else { continue }
            let hosted = view.hostedViews(in: row) + (raised[ObjectIdentifier(row)] ?? []).map { $0.view }
            ghosts[id] = (view.surface.ghost(of: row), view.hostedGhost(of: hosted, in: view.surface.shownFrame(of: row).frame))
        }
    }

    public func end(_ motion: LoomRowMotionPlan, view: LoomView?, rows: () -> [AnyHashable: Element]) {
        pending.merge(motion)
        depth -= 1
        guard depth == 0 else { return }
        defer { forget() }
        let motion = pending, hasFading = !fading.isEmpty || LoomHostMotion.now() < drawnGhostUntil
        guard LoomRowMotionRuntimePlan.shouldRunEnd(hasMotion: !motion.isEmpty, hasFading: hasFading, rescaling: false), let view, view.window != nil else { return }
        let rows = rows().filter { !LoomRowMotionRuntimePlan.isRowLifted($0.value, isLifted: view.isLifted) }, surface = view.surface
        surface.removeGhosts(Set(rows.keys))
        for id in rows.keys { fading.removeValue(forKey: id)?.removeFromSuperlayer() }
        guard !motion.isEmpty else { return }
        let targets = rows.mapValues(view.rect), raised = view.raisedLayers(in: rows)
        let held = motion.anchor.flatMap { anchor in rows[anchor].flatMap { row in captured[anchor]?.heldShift(to: view.rect(of: row), drawnBy: row.needsLayer ? nil : view.drawnParts(of: row), settled: view.rect) } } ?? 0
        var slides: [(part: Element, offset: CGPoint)] = []
        var riders: [(element: Element, view: LoomHostView, shifts: Bool, fades: Bool)] = []
        for (id, element) in rows {
            guard let target = targets[id]?.offsetBy(dx: 0, dy: held) else { continue }
            let previous = captured[id], step = policy.step(of: id, in: motion, captured: previous, target: target, hosted: false, down: 1), fades = step.entry.contains(.fades)
            guard step.start != nil || fades || step.clipsFrom != nil else { continue }
            let shift = step.start.map { $0.minY - target.minY }
            surface.moveRow(element, by: shift.map { CGPoint(x: 0, y: $0) }, fades: fades, from: step.clipsFrom, duration: policy.duration, curve: policy.preset)
            if let start = step.start, let previous {
                func animated(_ part: Element) -> Bool { part.style.animation > 0 }
                for part in view.drawnParts(of: element) {
                    let settled = view.rect(of: part).offsetBy(dx: 0, dy: held)
                    if let old = previous.drawnFrames[ObjectIdentifier(part)], !animated(part) {
                        let path = LoomRowCapture.drawnPath(from: old, to: settled, resizes: motion.resizes, grows: false)
                        slides.append((part, CGPoint(x: path.from.x - path.to.x, y: path.from.y - path.to.y - (start.minY - target.minY))))
                    }
                    guard step.holdsParts else { continue }
                    let top = previous.innerStart(of: part, from: start, to: target, settled: settled)
                    view.rowParts(shift: { _ in held }).hold(part, start: top, end: settled.minY, captured: previous.inner, movesItself: animated) { slides.append(($0, CGPoint(x: 0, y: $2))) }
                }
            }
            for hosted in view.hostedViews(in: element) {
                let settled = view.settledFrame(of: hosted), own = step.entry.nativeStart(of: hosted, in: previous).map { CGPoint(x: $0.minX - settled.minX, y: $0.minY - settled.minY - held) }
                hosted.ride(from: own ?? shift.map { CGPoint(x: hosted.slid?.x ?? 0, y: $0) }, fades: fades, along: policy)
            }
            for layer in raised[ObjectIdentifier(element)] ?? [] { riders.append((layer.element, layer.view, shift != nil, fades)) }
        }
        // Ask once for the whole change, before raised views read their parts' shifts.
        let moving = surface.movingParts(slides.map(\.part))
        for (part, offset) in slides where !moving.contains(ObjectIdentifier(part)) {
            surface.moveRow(part, by: offset, fades: false, from: nil, duration: policy.duration, curve: policy.preset)
        }
        for rider in riders {
            rider.view.ride(from: rider.shifts ? surface.rowShift(of: rider.element) : nil, fades: rider.fades, along: policy)
        }
        for id in motion.fadeOut where rows[id] == nil {
            guard let ghost = ghosts[id], let frame = captured[id]?.frame else { continue }
            if let drawn = ghost.drawn {
                drawnGhostUntil = max(drawnGhostUntil, LoomHostMotion.now() + policy.duration)
                surface.fade(drawn, as: id, in: frame, duration: policy.duration)
            }
            if let hosted = ghost.hosted { fade(hosted, as: id, over: view) }
        }
    }

    private func fade(_ ghost: SimpleLayer, as id: AnyHashable, over view: LoomView) {
        fading.updateValue(ghost, forKey: id)?.removeFromSuperlayer()
        view.layer?.addSublayer(ghost)
        ghost.animateAlpha(from: 1, to: 0, duration: policy.duration) { [weak self, weak ghost] _ in
            ghost?.removeFromSuperlayer()
            if let self, self.fading[id] === ghost { self.fading[id] = nil }
        }
    }

    private func forget() { (captured, ghosts, pending) = ([:], [:], LoomRowMotionPlan()) }

    @_spi(LoomDesktop) public static func cancelEntrance(of element: Element, in view: LoomView) {
        var cancelled = false
        func stop(_ host: LoomHostView) {
            if host.isSliding || host.isFading { cancelled = true }
            host.stopSliding()
            host.stopFading()
        }
        view.hostedViews(in: element).forEach(stop)
        for layer in view.hostedLayersInPlace where sequence(first: layer.element, next: \.parent).contains(where: { $0 === element }) {
            stop(layer.view)
        }
        if cancelled { LoomHostMotion.requestFrame(in: view.window) }
    }
}

private extension LoomRowMotionPolicy {
    func timing(_ name: String) -> LoomAnimationTiming { LoomAnimationTiming(kind: .timing(name), duration: duration, delay: 0) }
}

private extension LoomView {
    func hostedViews(in row: Element) -> [LoomHostView] {
        LoomRowLayers.hosted(in: row, outside: [], parent: \.superview, layer: nativeView(for:)).filter { $0.superview === self }
    }

    func settledFrame(of hosted: LoomHostView) -> CGRect { element(mounting: hosted).map(rect) ?? hosted.frame }

    func raisedLayers(in rows: [AnyHashable: Element]) -> [ObjectIdentifier: [(element: Element, view: LoomHostView)]] {
        let ids = Set(rows.values.map { ObjectIdentifier($0) })
        return hostedLayersInPlace.filter { !surface.drawsLayer(of: $0.element) }.reduce(into: [:]) { raised, layer in
            guard let row = sequence(first: layer.element, next: \.parent).first(where: { ids.contains(ObjectIdentifier($0)) }) else { return }
            raised[ObjectIdentifier(row), default: []].append((layer.element, layer.view))
        }
    }

    func hostedGhost(of views: [LoomHostView], in frame: CGRect) -> SimpleLayer? {
        let ghost = SimpleLayer()
        ghost.zPosition = 1
        for hosted in views where !hosted.isHidden {
            let clips = hosted.shownClips, whole = hosted.shownFrame, shown = whole.intersection(clips.viewport ?? whole).intersection(frame)
            guard !shown.isEmpty, let picture = hosted.picture(in: CGRect(origin: .zero, size: hosted.playedFrame.size)) else { continue }
            var layer = SimpleLayer(frame: whole)
            (layer.contents, layer.opacity) = (picture, Float(hosted.shownOpacity))
            (layer.cornerRadius, layer.maskedCorners, layer.masksToBounds) = (hosted.cornerRadius, hosted.maskedCorners, hosted.masksToBounds)
            func cut(to card: CGRect, _ corners: LoomCornerGeometry? = nil) {
                let outer = SimpleLayer(frame: card)
                outer.masksToBounds = true
                if let corners {
                    let shape = LoomShapeLayer()
                    (shape.frame, shape.path) = (outer.bounds, LoomShapePath(rounded: outer.bounds, corners: corners))
                    outer.mask = shape
                }
                layer.frame = layer.frame.offsetBy(dx: -card.minX, dy: -card.minY)
                outer.addSublayer(layer)
                layer = outer
            }
            if shown != whole { cut(to: shown) }
            for clip in clips.rounded where clip.cuts(shown) { cut(to: clip.rect, clip.corners) }
            ghost.addSublayer(layer)
        }
        return ghost.sublayers == nil ? nil : ghost
    }

    func partsInside(_ element: Element) -> [Element] { element.kind == .fits ? element.chosenAlternative.map { [$0] } ?? [] : element.layoutChildren }
    func drawnParts(of element: Element) -> [Element] { element.needsLayer ? [element] : partsInside(element).flatMap(drawnParts) }
    func rowParts(shift: @escaping (Element) -> CGFloat) -> LoomRowInnerMotion<Element> { LoomRowInnerMotion(children: partsInside, top: { self.rect(of: $0).minY + shift($0) }) }

    func rowCapture(of row: Element, reshapes: Bool) -> LoomRowCapture {
        let shown = surface.shownFrame(of: row), layers = drawnParts(of: row)
        var inner: [ObjectIdentifier: CGFloat] = [:]
        if reshapes { layers.forEach { rowParts(shift: { self.surface.rowShift(of: $0).y }).capture($0, into: &inner) } }
        func carried(_ frame: CGRect, by shift: CGPoint?) -> CGRect { frame.offsetBy(dx: shift?.x ?? 0, dy: shift?.y ?? 0) }
        let drawn = layers.filter { LoomRowMotionRuntimePlan.shouldCaptureDrawnLayer(isLayerless: !row.needsLayer, isFirst: $0 === row) }.map { (ObjectIdentifier($0), carried(rect(of: $0), by: surface.rowShift(of: $0))) }
        let natives = hostedViews(in: row).map { (ObjectIdentifier($0), carried(settledFrame(of: $0), by: $0.slid)) }
        return LoomRowCapture(frame: shown.frame, wasClipping: shown.isClipped, drawnFrames: Dictionary(uniqueKeysWithValues: drawn), nativeFrames: Dictionary(uniqueKeysWithValues: natives), inner: inner)
    }
}

public extension LoomView {
    func pinRows(to source: LoomView?) {
        rowPinSource?.rowPinFollowers.remove(self)
        rowPinSource = source
        source?.rowPinFollowers.insert(self)
        surface.pinRows(of: source?.surface)
    }

    func holdRowPins() { surface.holdRowPins() }
    func releaseRowPins(_ policy: LoomRowMotionPolicy?) { surface.releaseRowPins(duration: policy?.duration ?? 0, timing: .named(policy?.preset ?? "easeOut")) }

    func slideViewport(by offset: CGFloat, duration: Double, timing: LoomTiming) {
        guard offset != 0 else { return }
        viewportSlide = (LoomHostMotion.now() + duration, timing)
        ([self] + viewportFollowers.live).forEach { $0.slideOn(by: offset, duration, timing) }
    }

    func followViewportSlides(_ follower: LoomHostView) {
        viewportFollowers.insert(follower)
        guard let slide = viewportSlide, slide.end > LoomHostMotion.now() else { return }
        follower.slideOn(by: shownFrame.minY - frame.minY, slide.end - LoomHostMotion.now(), slide.timing)
    }

    func stopFollowingViewportSlides(_ follower: LoomHostView) { viewportFollowers.remove(follower) }
}

private extension LoomHostView {
    func ride(from offset: CGPoint?, fades: Bool, along policy: LoomRowMotionPolicy) {
        if let offset {
            stopSliding()
            if max(abs(offset.x), abs(offset.y)) > 0.25 { slide(from: offset, policy.timing(policy.preset), completion: nil) }
        }
        if fades { fade(from: 0, to: Double(alphaValue), policy.timing("easeOut"), completion: nil) }
    }

    func slideOn(by offset: CGFloat, _ duration: Double, _ timing: LoomTiming) {
        let kind: LoomAnimationTiming.Kind
        switch timing {
        case let .named(name): kind = .timing(name)
        case let .bezier(a, b, c, d): kind = .bezier(a, b, c, d)
        }
        slide(from: CGPoint(x: 0, y: shownFrame.minY - frame.minY + offset), LoomAnimationTiming(kind: kind, duration: duration, delay: 0), completion: nil)
    }
}
#endif
