import Foundation
import LoomCore

protocol LoomPendingRevealHost: AnyObject {
    var runtime: LoomRustSession { get }
    var pendingReveal: LoomPendingReveal? { get set }
    var pendingRevealScheduled: Bool { get set }
    var isPlacingMinimalReveal: Bool { get set }
    func element(id: String) -> Element?
    func rustRevealReady(_ id: String) -> Bool?
    func updateForMinimalReveal()
    func reveal(id: String, animated: Bool, flash: Bool) -> Bool
    func revealMinimally(id: String, edge: LoomRevealEdge, previous: String?)
}

extension LoomPendingRevealHost {
    func rustRevealReady(_ id: String) -> Bool? { nil }
    func cancelPendingMinimalReveal() {
        if pendingReveal?.isMinimal == true { pendingReveal = nil }
    }

    func recheckPendingMinimalReveal() {
        guard let pending = pendingReveal else { return }
        if !pending.recheck(canPlace: rustRevealReady(pending.id) ?? (element(id: pending.id) != nil || runtime.realizeRow(withId: pending.id) != nil)) { pendingReveal = nil }
    }

    func schedulePendingReveal() {
        guard !pendingRevealScheduled, let pending = pendingReveal, pending.isDue(isPresent: rustRevealReady(pending.id) ?? (element(id: pending.id) != nil)) else { return }
        pendingRevealScheduled = true
        DispatchQueue.main.async { [weak self] in self?.runPendingReveal(pending) }
    }

    private func runPendingReveal(_ pending: LoomPendingReveal) {
        let wasPlacing = isPlacingMinimalReveal
        defer { isPlacingMinimalReveal = wasPlacing }
        if pendingReveal === pending, pending.isMinimal { isPlacingMinimalReveal = true; updateForMinimalReveal() }
        pendingRevealScheduled = false
        let current = pendingReveal
        switch pending.step(replacedBy: current, isPresent: rustRevealReady(pending.id) ?? (element(id: pending.id) != nil), realizes: rustRevealReady(pending.id) ?? (runtime.realizeRow(withId: pending.id) != nil)) {
        case .reschedule: schedulePendingReveal()
        case .wait: break
        case let .center(flash):
            pendingReveal = nil
            if !reveal(id: pending.id, animated: true, flash: flash), pendingReveal == nil { pendingReveal = current }
        case let .place(edge, previous):
            let placementCompletion = pending.takePlacementCompletion()
            pendingReveal = nil
            revealMinimally(id: pending.id, edge: edge, previous: previous)
            placementCompletion?()
        }
    }
}

extension LoomView {
    public func revealWhenReady(id: String, flash: Bool = true) {
        pendingReveal = LoomPendingReveal(id: id, mode: .centered(flash: flash))
        schedulePendingReveal()
    }

    public func revealMinimalWhenReady(id: String, edge: String, previous: String? = nil) {
        revealMinimalWhenReady(id: id, edge: edge, previous: previous, placementCompletion: nil)
    }

    public func revealMinimalWhenReady(id: String, edge: String, previous: String? = nil, placementCompletion: (() -> Void)?) {
        cancelPendingMinimalReveal()
        guard let edge = LoomRevealEdge(rawValue: edge) else { placementCompletion?(); return }
        pendingReveal = LoomPendingReveal(id: id, mode: .minimal(edge: edge, previous: previous), placementCompletion: placementCompletion)
        schedulePendingReveal()
    }
}
