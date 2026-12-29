import Foundation
import LoomCore

extension LoomView {
    public static var busyAnnouncementDelay: Double = 0.25

    package func isBusy(_ e: Element) -> Bool { runtime.hasBusy && (rustPage?.isBusy(e) ?? e.isInBusySubtree) }

    public var hasBusyElement: Bool { rustDeferredLayout && rustPage?.isLive == true ? rustPage?.hasBusy == true : runtime.hasBeenBusy && LoomBusyAnnouncement.containsBusy(runtime.root) }

    func syncBusyAnnouncement() {
        switch busyAnnouncement.update(busy: hasBusyElement, generation: runtime.busyGeneration) {
        case let .schedule(generation):
            DispatchQueue.main.asyncAfter(deadline: .now() + LoomView.busyAnnouncementDelay) { [weak self] in
                guard let self, self.busyAnnouncement.beginSpeaking(generation) else { return }
                self.announceBusy(LoomView.busyLoadingText)
            }
        case .done:
            announceBusyDone()
        case .none:
            break
        }
    }
}
