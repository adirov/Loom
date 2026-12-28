import LoomCore
import LoomCoreAnimation

extension LoomView {
    func syncInactivePause() {
        guard pausesWhenInactive, frameWindow?.isKeyWindow == false else {
            if inactivePaused { resetInactivePause() }
            return
        }
        if let id = inactivePauseRootId {
            if let root = element(id: id) { pauseRepeating(in: root) }
        } else if !inactivePaused {
            renderer.collectsCreated = true
            let roots = [content, raisedView?.content, belowView?.content] + mediaContainers.values.map { $0.document.raised?.content }
            for case let root? in roots { LoomInactivePauseTree.pauseRepeating(in: root, store: renderer) }
        } else if !renderer.createdSincePause.isEmpty {
            let created = renderer.createdSincePause
            renderer.createdSincePause.removeAll(keepingCapacity: true)
            renderer.inactivePauseMark = LoomInactivePausePolicy.nextMark(after: renderer.inactivePauseMark)
            for layer in created where layer.owner != nil && layer.hasParentLayer {
                LoomInactivePauseTree.pauseRepeating(in: layer, mark: renderer.inactivePauseMark, store: renderer)
            }
        }
        inactivePaused = true
        for layer in inactivePausedLayers.allObjects { LoomInactivePauseTree.removeStalledAnimations(in: layer) }
        #if !LOOM_NO_SWIFT_ENGINE
        renderer.finishRetirements { $0.animation(forKey: "retire") == nil }
        #endif
    }

    func resetInactivePause() {
        inactivePaused = false
        renderer.collectsCreated = false
        renderer.createdSincePause.removeAll()
        for layer in inactivePausedLayers.allObjects { layer.resumeAnimations() }
        inactivePausedLayers.removeAllObjects()
    }

    private func pauseRepeating(in element: Element) {
        if let layer = element.renderObject as? LoomPausableLayer {
            LoomInactivePauseTree.pauseRepeating(in: layer, store: renderer)
        } else {
            for child in element.children { pauseRepeating(in: child) }
        }
    }

    static func repeatsForever(_ layer: LoomPausableLayer) -> Bool { LoomInactivePauseTree.repeatsForever(layer) }
}
