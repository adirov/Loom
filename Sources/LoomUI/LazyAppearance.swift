import Foundation
import LoomCore

typealias LoomLazyAppearances = LoomLazyAppearanceCoordinator

extension LoomView {
    var activeLazyAppearances: LoomLazyAppearances? {
        LoomLazyAppearanceScheduling.activeCoordinator(for: runtime, cached: &lazyAppearances)
    }

    func flushLazyAppearances() {
        guard let tracker = activeLazyAppearances else { return }
        tracker.flush(updating: updating, switches: layoutEngine.alternativeSwitchCount) {
            update(force: false)
        }
    }
}
