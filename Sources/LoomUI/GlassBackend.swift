import Foundation
import LoomCore

public extension LoomGlassSetup {
    static var isEnabled: Bool {
        get { LoomMetalGlass.enabled }
        set {
            guard newValue != LoomMetalGlass.enabled else { return }
            LoomMetalGlass.enabled = newValue
            LoomMetalGlass.contentsChanged()
        }
    }

    static var backend: LoomGlassBackend {
        get { LoomGlassBackends.shared.requested }
        set {
            LoomGlassBackends.shared.requested = newValue
            LoomGlassBackends.shared.prepare()
        }
    }

    static func use(_ backend: LoomGlassBackend, gpui bundle: Bundle? = nil) {
        if let bundle { LoomGlassBackends.shared.bundle = bundle }
        self.backend = backend
        isEnabled = true
    }
}

final class LoomGlassBackends {
    static let shared = LoomGlassBackends(environment: ProcessInfo.processInfo.environment)
    static let bundleName = "LoomGPUI.bundle"

    private var policy: LoomGlassBackendPolicy
    var isRequestedByEnvironment: Bool { policy.isRequestedByEnvironment }
    var requested: LoomGlassBackend {
        get { policy.requested }
        set { if policy.select(newValue) { changed() } }
    }
    var bundle: Bundle? { didSet { if bundle !== oldValue { changed() } } }
    private let find: (LoomGlassBackends) -> LoomGlassGPUI?
    private let warm: (LoomGlassGPUI) -> Void
    private let cache = LoomGlassRendererCache<LoomGlassGPUI>()

    init(environment: [String: String], find: @escaping (LoomGlassBackends) -> LoomGlassGPUI? = { $0.load() },
         warm: @escaping (LoomGlassGPUI) -> Void = { LoomGlassWarmUp.shared.start($0) }) {
        policy = LoomGlassBackendPolicy(environment: environment)
        self.find = find
        self.warm = warm
    }

    var active: LoomGlassBackend { policy.active(hasGPUI: gpui != nil) }

    var gpui: LoomGlassGPUI? {
        cache.resolve(for: requested, find: {
            let made = self.find(self)
            if made == nil { NSLog("Loom glass: the GPUI renderer is not available, Metal draws the glass") }
            return made
        }, warm: warm)
    }

    func prepare() {
        guard requested == .gpui else { return }
        DispatchQueue.main.async { _ = self.gpui }
    }

    private func changed() {
        cache.invalidate()
        LoomMetalGlass.contentsChanged()
    }

    private func load() -> LoomGlassGPUI? {
        let candidates = [bundle, namedBundle, Bundle.main.builtInPlugInsURL.flatMap { Bundle(url: $0.appendingPathComponent(Self.bundleName)) }]
        for case let candidate? in candidates {
            guard let type = candidate.principalClass as? ValueTransformer.Type else { continue }
            if let gpui = LoomGlassGPUI(type.init()) { return gpui }
        }
        return nil
    }

    private var namedBundle: Bundle? {
#if DEBUG || LOOM_BENCH
        return policy.bundlePath.flatMap { Bundle(path: $0) }
#else
        return nil
#endif
    }
}
