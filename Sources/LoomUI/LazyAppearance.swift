import Foundation
import LoomCore

typealias LoomLazyAppearances = LoomLazyAppearanceCoordinator

extension LoomView {
    var activeLazyAppearances: LoomLazyAppearances? {
        LoomLazyAppearanceScheduling.activeCoordinator(for: runtime, cached: &lazyAppearances)
    }

    func scheduleLazyAppearances() {
        guard let work = LoomLazyAppearanceScheduling.PendingFlush(activeLazyAppearances) else { return }
        DispatchQueue.main.async { [weak self] in
            work.run { self?.flushLazyAppearances() }
        }
    }

    func flushLazyAppearances() {
        guard let tracker = activeLazyAppearances else { return }
        tracker.flush(updating: updating, switches: layoutEngine.alternativeSwitchCount) {
            update(force: false)
        }
    }
}
