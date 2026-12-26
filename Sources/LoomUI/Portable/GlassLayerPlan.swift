import Foundation

struct LoomPinnedLayers {
    private var ids = Set<ObjectIdentifier>()

    mutating func insert(_ id: ObjectIdentifier) { ids.insert(id) }
    mutating func remove(_ id: ObjectIdentifier) { ids.remove(id) }

    func contains(_ layer: AnyObject) -> Bool {
        !ids.isEmpty && ids.contains(ObjectIdentifier(layer))
    }

    func unpinned<Layer: AnyObject>(_ layers: [Layer]?) -> [Layer]? {
        guard !ids.isEmpty, let layers, let first = layers.firstIndex(where: contains) else { return layers }
        var kept = Array(layers[..<first])
        for layer in layers.dropFirst(first + 1) where !contains(layer) {
            kept.append(layer)
        }
        return kept
    }
}
