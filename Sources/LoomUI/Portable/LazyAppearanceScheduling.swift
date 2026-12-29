import LoomCore

enum LoomLazyAppearanceScheduling {
    static func activeCoordinator(for runtime: LoomRustSession, cached: inout LoomLazyAppearanceCoordinator?) -> LoomLazyAppearanceCoordinator? {
        if cached?.runtime !== runtime {
            cached = LoomLazyAppearanceCoordinator(runtime: runtime)
        }
        guard let cached, cached.enabled else { return nil }
        return cached
    }

    struct PendingFlush {
        private weak var coordinator: LoomLazyAppearanceCoordinator?

        init?(_ coordinator: LoomLazyAppearanceCoordinator?) {
            guard let coordinator, coordinator.requestSchedule() else { return nil }
            self.coordinator = coordinator
        }

        func run(_ flush: () -> Void) {
            coordinator?.finishSchedule()
            flush()
        }
    }
}
