import LoomCore

extension LoomView: LoomPaintedHitHost {}

extension LoomView: LoomHitRoutingHost {
    func passesHits(_ id: ObjectIdentifier, _ policy: LoomNativeHitPolicy, isHitItself: Bool, clippedAt local: CGPoint?) -> Bool {
        policy.passes(isHitItself: isHitItself, isClipped: local.map { clippedAway(id, at: $0) } == true)
    }

    private func clippedAway(_ id: ObjectIdentifier, at local: CGPoint) -> Bool {
        guard let owners = clipOwners[id], let e = renderer.controls[id] else { return false }
        return LoomHitClip.cuts(local, off: e, owners: owners, frame: { renderer.layerFrameInRoot($0) ?? rustPage?.inputFrame($0) })
    }

    var paintsBackground: Bool { content.backgroundColor.map { $0.alpha > 0 } == true }
}
