import Foundation
import LoomCore
import LoomModelPayload

public enum Loom3D {
    public static var modelLoader: ((_ name: String, _ completion: @escaping (Data?) -> Void) -> Void)?

    public static func registerModelPayload(name: String, data: Data) {
        ModelLibrary.registerPayload(name: name, data: data)
    }

    public static func registerModel(name: String, payload: ModelPreviewPayload) {
        ModelLibrary.register(name: name, payload: payload)
    }

    public static func unregisterModel(name: String) {
        ModelLibrary.unregister(name: name)
    }

    public static func clearModelCache() {
        ModelLibrary.clearCache()
    }
}

final class ModelRequests3D {
    private static let maxRequests = 64
    private var requested: Set<String> = []
    private var assets: [String: Model3DAsset] = [:]
    private var bytes = 0
    private let changed: () -> Void

    init(changed: @escaping () -> Void) { self.changed = changed }

    func asset(named name: String, trust: LoomTrust) -> Model3DAsset? {
        guard trust == .app else { return nil }
        if let asset = assets[name] ?? ModelLibrary.asset(named: name, trust: trust) { return asset }
        guard let loader = Loom3D.modelLoader, requested.count < Self.maxRequests, requested.insert(name).inserted else { return nil }
        loader(name) { [weak self] data in
            DispatchQueue.main.async { data.map { self?.add($0, named: name, trust: trust) } }
        }
        return nil
    }

    private func add(_ data: Data, named name: String, trust: LoomTrust) {
        var limits = ModelLibrary.limits(for: trust)
        limits.maxPayloadBytes -= bytes
        guard assets[name] == nil, let asset = try? Model3DAsset(id: name, data: data, limits: limits), asset.byteCost <= limits.maxPayloadBytes else { return }
        assets[name] = asset
        bytes += asset.byteCost
        changed()
    }
}
