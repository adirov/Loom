import Foundation
import LoomCore
import LoomCoreAnimationCA

final class LoomRowPins: LoomViewPlugin {
    private weak var view: LoomView?
    private let state = LoomRowPinState()
    private var held = false
    private var motionSerial = 0
    private var announcing = false
    private var movedAt: TimeInterval = 0
    private let motion = LoomRowPinMotion()

    init(view: LoomView) { self.view = view }

    var needs: LoomPluginNeeds { [.transforms, .hitMapping] }
    var blocksScrollFastPath: Bool { false }
    private var reducesMotion: Bool { LoomStandardLibrary.reduceMotionOverride ?? LoomMotionPreferences.reduceMotion }

    func detach(_ view: LoomView) { motion.stopAll() }

    func shift(for element: Element) -> CGFloat? {
        state.shift(for: element, following: view?.rowPinSource != nil)
    }

    func nextMotionKey() -> String {
        motionSerial &+= 1
        return "loom.rowPin.move.\(motionSerial)"
    }

    func didRender(_ view: LoomView) {
        state.collect(in: view.runtime.root)
        place()
    }

    func sourceChanged() {
        let elements = state.elements
        state.resetSource()
        for (element, _, _) in elements { view?.refreshTransform(element) }
        place()
    }

    func rowsChanged() {
        state.rowCache.reset()
        place()
    }

    func hold() {
        held = true
        guard state.before == nil else { return }
        let source = view?.rowPinSource, scroll = source?.firstScroll()
        state.hold(scroll: scroll, rows: source.flatMap { source in scroll.flatMap { state.rowCache.rows(of: $0, in: source.runtime) } })
    }

    func release(duration: Double, animate: (Element, [CGFloat], [CGFloat]) -> Void) {
        held = false
        place()
        let motions = state.release(animated: duration > 0 && view?.window != nil && !reducesMotion)
        guard !motions.isEmpty else { return }
        for motion in motions { animate(motion.element, motion.values, motion.progress) }
        view?.pluginMovedLayers()
    }

    func place() {
        guard !held, let view, let source = view.rowPinSource, let scroll = source.firstScroll(), let rows = state.rowCache.rows(of: scroll, in: source.runtime) else { return }
        let offset = scroll.scrollOffset.y
        if !announcing, state.updateWindow(rows: rows, at: offset, viewport: scroll.frame.height, in: view.runtime) != nil {
            announcing = true
            view.updateNow()
            announcing = false
        }
        var result: (moved: Bool, changes: [LoomRowPinHeldChange]) = (false, [])
        let allowHop = view.window != nil && !reducesMotion
        motion.place(in: view, source: source, scroll: scroll) { scale, glide in
            result = state.place(scroll: scroll, rows: rows, scale: scale, heldAlong: [offset] + (glide?.offsets ?? []).map { offset + $0 }, awayAt: offset, allowHop: allowHop) { plan, step in
                if step.moved { view.refreshTransform(step.element) }
                motion.apply(to: step.element, in: view, shift: step.shift, hop: step.hop, key: nextMotionKey(), glide: glide) { path in
                    plan.glide(step.item, times: path.times, offsets: path.offsets, from: offset)
                }
            }
        }
        mirrorAll()
        if result.moved { view.pluginMovedLayers() }
        if LoomRowPinHeldState.report(result.changes, to: view.runtime) { view.updateIfPending() }
    }

    func mirrorAll() {
        guard let page = view?.rustPage else { return }
        LoomLayerTransaction.still {
            for entry in state.elements {
                guard let layer = page.pinnedLayer(of: entry.element) else { continue }
                layer.transform = CATransform3DMakeTranslation(0, shift(for: entry.element) ?? 0, 0)
                guard let own = entry.element.renderObject as? CALayer else { continue }
                let moves = (own.animationKeys() ?? []).filter { $0.hasPrefix("loom.rowPin.") }
                for key in layer.animationKeys() ?? [] where !moves.contains(key) { layer.removeAnimation(forKey: key) }
                for key in moves { own.animation(forKey: key).map { layer.add($0, forKey: key) } }
            }
        }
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

struct LoomRowPinFollower {
    weak var view: LoomView?
}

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

    func notePinnedRowsRendered() {
        for follower in rowPinFollowers { follower.view?.rowPins?.rowsChanged() }
    }

    func notePinnedRowsGlide() {
        for follower in rowPinFollowers { follower.view?.rowPins?.place() }
    }
}
