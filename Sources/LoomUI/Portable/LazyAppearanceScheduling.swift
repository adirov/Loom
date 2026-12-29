import LoomCore

enum LoomLazyAppearanceScheduling {
    static func activeCoordinator(for runtime: LoomRustSession, cached: inout LoomLazyAppearanceCoordinator?) -> LoomLazyAppearanceCoordinator? {
        if cached?.runtime !== runtime {
            cached = LoomLazyAppearanceCoordinator(runtime: runtime)
        }
        guard let cached, cached.enabled else { return nil }
        return cached
    }
}
