import CLoomBridge
import Foundation

package enum ModalMorphSource {
    package static let snapshotMaxAge: TimeInterval = 0.4
    static let snapshotExpiry = snapshotMaxAge + 0.05
    package static let ownerMaxAge: TimeInterval = 60

    static func usable(_ rect: CGRect) -> Bool {
        loom_nav_moves(abs(rect.size.width), abs(rect.size.height))
    }

    package static func accepts(inWindow: Bool, held: Bool = false, hidden: @autoclosure () -> Bool, bounds: @autoclosure () -> CGRect) -> Bool {
        inWindow && (held || !hidden()) && usable(bounds())
    }
}

package final class ModalMorphHandoff<Image, Owner: AnyObject> {
    private var pending: (image: Image, screenRect: CGRect, time: TimeInterval)?
    private var generation = 0
    private weak var owner: Owner?
    private var ownerTime: TimeInterval = 0

    package var hasSnapshot: Bool { pending != nil }

    package func register(image: Image, screenRect: CGRect, at time: TimeInterval) -> Int {
        generation += 1
        pending = (image, screenRect, time)
        return generation
    }

    package func expire(_ registration: Int) {
        if generation == registration { clear() }
    }

    package func clear() {
        pending = nil
    }

    package func consumeSnapshot(at time: TimeInterval) -> (image: Image, screenRect: CGRect)? {
        defer { pending = nil }
        guard let pending, time - pending.time < ModalMorphSource.snapshotMaxAge, ModalMorphSource.usable(pending.screenRect) else { return nil }
        return (pending.image, pending.screenRect)
    }

    package func registerOwner(_ view: Owner?, at time: TimeInterval) {
        owner = view
        ownerTime = time
    }

    package func clearOwner(_ view: Owner) {
        if owner === view { owner = nil }
    }

    package func consumeOwner(at time: TimeInterval, attachedBounds: (Owner) -> CGRect?) -> Owner? {
        defer { owner = nil }
        guard let owner, time - ownerTime < ModalMorphSource.ownerMaxAge,
              let bounds = attachedBounds(owner), ModalMorphSource.usable(bounds) else { return nil }
        return owner
    }
}
