import LoomCore
import LoomCoreAnimation

extension LoomView {
    func syncInactivePause() {
        guard pausesWhenInactive, frameWindow?.isKeyWindow == false else {
            if inactivePaused { resetInactivePause() }
            return
        }
        let roots: [CALayer?]
        if let id = inactivePauseRootId {
            roots = attachmentLayers(id: id)
        } else if !inactivePaused {
            let planes = rustPage?.snapshotPlanes
            roots = [planes?.main, planes?.lower, planes?.upper, content, raisedView?.content, belowView?.content]
                + mediaContainers.values.map { $0.document.raised?.content }
        } else {
            roots = renderer.createdSincePause
        }
        renderer.createdSincePause.removeAll(keepingCapacity: true)
        for case let root? in roots { LoomInactivePauseTree.pauseRepeating(in: root, store: renderer) }
        inactivePaused = true
        for layer in inactivePausedLayers.allObjects { LoomInactivePauseTree.removeStalledAnimations(in: layer) }
    }

    func resetInactivePause() {
        inactivePaused = false
        renderer.createdSincePause.removeAll()
        for layer in inactivePausedLayers.allObjects { layer.resumeAnimations() }
        inactivePausedLayers.removeAllObjects()
    }

    static func repeatsForever(_ layer: LoomPausableLayer) -> Bool { LoomInactivePauseTree.repeatsForever(layer) }
}
