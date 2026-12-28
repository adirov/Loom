import LoomCore

extension LoomTransitionHost {
    func noteSinkingExit(_ l: LoomLayer, side: LoomTransition.Side, owner: Element) {
        guard side.sinksBelowSiblings else { return }
        pendingSinks.append((l, LoomSinkOrder.prefix(of: owner.style.id)))
    }

    func sinkRetiringLayers() {
        let sinks = pendingSinks
        pendingSinks.removeAll()
        for (layer, prefix) in sinks {
            guard let host = layer.superlayer, let sublayers = host.sublayers,
                  let current = sublayers.firstIndex(where: { $0 === layer }),
                  let target = LoomSinkOrder.target(from: current, prefix: prefix, ownerID: { (sublayers[$0] as? LoomLayer)?.owner?.style.id }) else { continue }
            LoomLayerTransaction.still { host.insertSublayer(layer, below: sublayers[target]) }
        }
    }
}
