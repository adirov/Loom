import Foundation

package final class LoomLazyAppearanceCoordinator {
    package static let maximumFlushPasses = 4

    package weak var runtime: LoomRustSession?
    package let enabled: Bool
    package lazy var appearances = LoomAppearanceTracker()
    package var flushing = false
    package var scheduled = false

    package init(runtime: LoomRustSession) {
        self.runtime = runtime
        enabled = runtime.document.hasAppearanceHandlers
    }

    package func requestSchedule() -> Bool {
        guard enabled, !scheduled else { return false }
        scheduled = true
        return true
    }

    package func finishSchedule() {
        scheduled = false
    }

    @discardableResult
    package func flush(updating: Bool, switches: @autoclosure () -> Int, didUpdate: () -> Void) -> Int {
        guard enabled, !flushing, !updating, let runtime else { return 0 }
        flushing = true
        defer { flushing = false }
        var passes = 0
        for _ in 0 ..< Self.maximumFlushPasses {
            guard appearances.update(runtime, switches: switches()) else { break }
            passes += 1
            didUpdate()
        }
        return passes
    }
}
