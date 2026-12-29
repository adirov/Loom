import Foundation
import LoomCore
import LoomCoreAnimationCA

final class LoomRowPins: LoomViewPlugin {
    private weak var view: LoomView?
    let state = LoomRowPinState()
    private var motionSerial = 0, announcing = false, releasing = false
    private var heldOrigin: CGFloat?, rowSlide: (animation: CABasicAnimation, distance: CGFloat)?
    private var movedAt: TimeInterval = 0
    let follower = LoomGlideFollower(key: "loom.rowPin.glide")

    init(view: LoomView) { self.view = view }

    var needs: LoomPluginNeeds { [.transforms, .hitMapping] }
    var blocksScrollFastPath: Bool { false }
    private var reducesMotion: Bool { LoomStandardLibrary.reduceMotionOverride ?? LoomMotionPreferences.reduceMotion }

    func detach(_ view: LoomView) { follower.stopAll() }

    func shift(for element: Element) -> CGFloat? { state.shift(for: element, following: view?.rowPinSource != nil) }
    func nextMotionKey() -> String { motionSerial &+= 1; return "loom.rowPin.move.\(motionSerial)" }

    func didRender(_ view: LoomView) {
        guard !view.rustDeferredLayout else { return }
        state.collect(in: view.runtime.root); place()
    }

    func sourceChanged() {
        rowSlide = nil
        state.resetSource()
        for (element, _, _) in state.elements { view?.refreshTransform(element) }
        place()
    }

    private func rows(_ scroll: Element, in source: LoomView) -> LoomPinRows? {
        source.rustDeferredLayout || source.runtime.usesPlatformNodes ? source.rustPage?.pinRows(scroll) : state.rowCache.rows(of: scroll, in: source.runtime)
    }

    func hold() {
        guard state.before == nil else { return }
        place()
        let source = view?.rowPinSource, scroll = source?.firstScroll()
        rowSlide = nil
        heldOrigin = scroll?.rowMotionOrigin ?? 0
        state.hold(list: source.flatMap { source in scroll.flatMap { scroll in rows(scroll, in: source).map { (scroll, $0) } } })
    }

    func followRows(_ animation: CABasicAnimation, at origin: CGFloat) {
        if let heldOrigin { rowSlide = (animation, heldOrigin - origin) }
    }

    func release(duration: Double, timing: CAMediaTimingFunction) {
        let animated = duration > 0 && view?.window != nil && !reducesMotion
        heldOrigin = nil; if !animated { rowSlide = nil }
        place()
        let motions = state.release(duration: duration, canAnimate: animated), slide = rowSlide
        guard let view, !motions.isEmpty else { rowSlide = nil; return }
        releasing = true
        let retiring = state.hasDepartingPins && slide != nil
        if retiring {
            LoomLayerTransaction.begin()
            LoomLayerTransaction.onCompletion { [weak self] in
                guard let self, self.rowSlide?.animation === slide?.animation else { return }
                self.rowSlide = nil
                self.place()
            }
        } else { rowSlide = nil }
        for move in motions {
            let key = nextMotionKey()
            for layer in view.rowPinLayers(move.element) {
                if let slide, move.values.count == 2, abs(move.values[0] - slide.distance) < 0.01 {
                    layer.add(slide.animation, forKey: LoomRowMotion.positionKey)
                } else {
                    layer.removeAnimation(forKey: LoomRowMotion.positionKey)
                    LoomRowMotion.installVerticalKeyframes(on: layer, values: move.values, progress: move.progress, duration: duration, timing: timing, key: key)
                }
            }
        }
        if retiring { LoomLayerTransaction.commit() }
        view.pluginMovedLayers()
    }

    func collect(_ entries: [LoomRowPinEntry]) { state.collect(entries) }

    func place(rowsChanged: Bool = false, scrolling: Bool = false) {
        if rowsChanged { state.rowCache.reset() }
        guard heldOrigin == nil, let view, let source = view.rowPinSource, let scroll = source.firstScroll(), let rows = rows(scroll, in: source) else { view?.rustPage?.positionPins(self); return }
        if scrolling { rowSlide = nil }
        let offset = scroll.scrollPosition, live = source.rustPage?.isLive == true
        if !announcing, state.updateWindow(rows: rows, at: offset, viewport: scroll.frame.height, in: view.runtime) != nil {
            announcing = true; view.updateNow(); announcing = false
        }
        var result: (moved: Bool, changes: [LoomRowPinHeldChange]) = (false, [])
        let glide = (live ? nil : source.glidePath(of: scroll)) ?? Self.flightPath(of: scroll, page: live && loomRustControls ? source.rustPage : nil)
        let allowHop = view.window != nil && !reducesMotion && glide == nil && !source.isGliding(scroll) && offset == scroll.clampedScrollOffset(offset)
        LoomLayerTransaction.still {
            if scrolling, !releasing, glide == nil, follower.isEmpty, view.rustPage?.slidePins([.string("scrollPins"), .double(offset)], state) == true { return }
            result = state.place(scroll: scroll, rows: rows, scale: view.content.contentsScale, heldAlong: [offset] + (glide?.offsets ?? []).map { offset + $0 }, awayAt: offset, allowHop: allowHop, keepDeparting: rowSlide != nil) { plan, step in
                if step.moved && (!live || step.element.renderObject != nil || step.shift == 0 || !LoomView.isPosed(step.element)) { view.refreshTransform(step.element) }
                apply(step, in: view, direct: live && glide == nil, scrolling: scrolling, glide: glide) { path in
                    plan.glide(step.item, times: path.times, offsets: path.offsets, from: offset)
                }
            }
            view.rustPage?.positionPins(self, scrolling: scrolling)
        }
        if scrolling { releasing = false }
        if result.moved { view.pluginMovedLayers() }
        if LoomRowPinHeldState.report(result.changes, to: view.runtime) { view.updateIfPending() }
    }

    func scrolled() {
        place(scrolling: true)
        guard let view, let source = view.rowPinSource, let scroll = source.firstScroll(), let rows = rows(scroll, in: source) else { return }
        guard let change = state.scrollState.moved(to: LoomRowPinScrollView(scroll: scroll, rows: rows), handler: view.runtime.hasHandler("rowPinScroll")) else { return }
        movedAt = LoomHostClock.now
        if change.starts {
            tell(view, moving: true)
            settle(after: LoomRowPinScrollState.rest)
        }
    }

    private func settle(after delay: TimeInterval) {
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in
            guard let self, let view = self.view else { return }
            let left = self.movedAt + LoomRowPinScrollState.rest - LoomHostClock.now
            if left > 0.001 { return self.settle(after: left) }
            guard self.state.scrollState.rested() else { return }
            self.tell(view, moving: false)
        }
    }

    private func tell(_ view: LoomView, moving: Bool) {
        view.runtime.handle("rowPinScroll", [.bool(moving)])
        view.updateIfPending()
    }
}

struct LoomRowPinFollower { weak var view: LoomView? }

extension LoomView {
    private var rowPins: LoomRowPins? { plugin(LoomRowPins.self) }

    public func pinRows(to source: LoomView?) {
        guard rowPinSource !== source else { return }
        if let old = rowPinSource {
            if let observer = rowPinObserver { old.removeScrollObserver(observer) }
            old.rowPinFollowers.removeAll { $0.view == nil || $0.view === self }
        }
        rowPinSource = source
        rowPinObserver = source?.addScrollObserver { [weak self] _ in self?.rowPins?.scrolled() }
        source?.rowPinFollowers.append(LoomRowPinFollower(view: self))
        rowPins?.sourceChanged()
    }

    public func holdRowPins() { rowPins?.hold() }

    func notePinnedRowsRendered() { rowPinFollowers.forEach { $0.view?.rowPins?.place(rowsChanged: true) } }
    func notePinnedRowsGlide() { rowPinFollowers.forEach { $0.view?.rowPins?.place() } }
}
