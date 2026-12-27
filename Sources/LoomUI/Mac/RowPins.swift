import Foundation
import LoomCore
import LoomCoreAnimationCA

final class LoomRowPins: LoomViewPlugin {
    private weak var view: LoomView?
    private let state = LoomRowPinState()
    private var motionSerial = 0, held = false, announcing = false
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
        state.collect(in: view.runtime.root)
        place()
    }

    func sourceChanged() {
        state.resetSource()
        for (element, _, _) in state.elements { view?.refreshTransform(element) }
        place()
    }

    func hold() {
        held = true
        guard state.before == nil else { return }
        let source = view?.rowPinSource, scroll = source?.firstScroll()
        state.hold(scroll: scroll, rows: source.flatMap { source in scroll.flatMap { state.rowCache.rows(of: $0, in: source.runtime) } })
    }

    func release(duration: Double, timing: CAMediaTimingFunction) {
        held = false
        place()
        let motions = state.release(animated: duration > 0 && view?.window != nil && !reducesMotion)
        guard let view, !motions.isEmpty else { return }
        for move in motions {
            let key = nextMotionKey()
            for layer in view.rowPinLayers(move.element) {
                LoomRowMotion.installVerticalKeyframes(on: layer, values: move.values, progress: move.progress, duration: duration, timing: timing, key: key)
            }
        }
        view.pluginMovedLayers()
    }

    func place(rowsChanged: Bool = false) {
        if rowsChanged { state.rowCache.reset() }
        guard !held, let view, let source = view.rowPinSource, let scroll = source.firstScroll(), let rows = state.rowCache.rows(of: scroll, in: source.runtime) else { return }
        let offset = scroll.scrollOffset.y
        if !announcing, state.updateWindow(rows: rows, at: offset, viewport: scroll.frame.height, in: view.runtime) != nil {
            announcing = true
            view.updateNow()
            announcing = false
        }
        var result: (moved: Bool, changes: [LoomRowPinHeldChange]) = (false, [])
        let live = source.rustPage?.isLive == true
        let glide = (live ? nil : source.glidePath(of: scroll)) ?? flightPath(of: scroll)
        LoomLayerTransaction.still {
            result = state.place(scroll: scroll, rows: rows, scale: view.content.contentsScale, heldAlong: [offset] + (glide?.offsets ?? []).map { offset + $0 }, awayAt: offset, allowHop: !live && view.window != nil && !reducesMotion) { plan, step in
                if step.moved { view.refreshTransform(step.element) }
                apply(step, in: view, direct: live && glide == nil, glide: glide) { path in
                    plan.glide(step.item, times: path.times, offsets: path.offsets, from: offset)
                }
            }
        }
        if result.moved { view.pluginMovedLayers() }
        if LoomRowPinHeldState.report(result.changes, to: view.runtime) { view.updateIfPending() }
    }

    func scrolled() {
        place()
        guard let view, let source = view.rowPinSource, let scroll = source.firstScroll(), let rows = state.rowCache.rows(of: scroll, in: source.runtime) else { return }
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
        source?.wakeSwiftLayout()
        rowPins?.sourceChanged()
    }

    public func holdRowPins() { rowPins?.hold() }

    func notePinnedRowsRendered() { rowPinFollowers.forEach { $0.view?.rowPins?.place(rowsChanged: true) } }
    func notePinnedRowsGlide() { rowPinFollowers.forEach { $0.view?.rowPins?.place() } }
}
