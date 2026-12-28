import LoomCore
import LoomCoreAnimation

extension LoomView {
    var isInactiveForPause: Bool {
        guard pausesWhenInactive, let window = frameWindow else { return false }
        return !window.isKeyWindow
    }

    func syncInactivePause() {
        let pause = isInactiveForPause
        guard pause else {
            if inactivePaused { resetInactivePause() }
            return
        }
        if let id = inactivePauseRootId {
            inactivePaused = true
            if let root = element(id: id) { pauseRepeating(in: root) }
        } else if inactivePaused {
            pauseCreatedLayers()
        } else {
            inactivePaused = true
            renderer.collectsCreated = true
            pauseRepeatingLayers()
        }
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

    private func pauseCreatedLayers() {
        guard !renderer.createdSincePause.isEmpty else { return }
        let created = renderer.createdSincePause
        renderer.createdSincePause.removeAll(keepingCapacity: true)
        renderer.inactivePauseMark = LoomInactivePausePolicy.nextMark(after: renderer.inactivePauseMark)
        let mark = renderer.inactivePauseMark
        for layer in created where layer.owner != nil && layer.hasParentLayer {
            LoomInactivePauseTree.pauseRepeating(in: layer, mark: mark, store: renderer)
        }
    }

    private func pauseRepeatingLayers() {
        var roots: [LoomPausableLayer] = [content]
        if let raised = raisedView?.content { roots.append(raised) }
        if let below = belowView?.content { roots.append(below) }
        for container in mediaContainers.values {
            if let raised = container.document.raised?.content { roots.append(raised) }
        }
        for root in roots { LoomInactivePauseTree.pauseRepeating(in: root, store: renderer) }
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
