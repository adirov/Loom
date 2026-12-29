import CLoomBridge
import Foundation
import LoomCore

struct LoomSwipeWheel<Held> {
    enum State {
        case idle, waitingForDirection(Held), tracking(translation: CGFloat, skipsNextChange: Bool), suppressingMomentum
    }
    private(set) var state = State.idle
    fileprivate var binding: LoomRevealState {
        switch state {
        case .idle: return .init()
        case .waitingForDirection: return .init(kind: 1, translation: 0, skip: false)
        case let .tracking(t, skip): return .init(kind: 2, translation: t, skip: skip)
        case .suppressingMomentum: return .init(kind: 3, translation: 0, skip: false)
        }
    }
    fileprivate mutating func apply(_ s: LoomRevealState) {
        switch s.kind {
        case 1: break
        case 2: state = .tracking(translation: s.translation, skipsNextChange: s.skip)
        case 3: state = .suppressingMomentum
        default: state = .idle
        }
    }
    var isTracking: Bool { if case .tracking = state { return true }; return false }
    mutating func reset() { state = .idle }
    mutating func hold(_ held: Held) { state = .waitingForDirection(held) }
    mutating func release() -> Held? {
        guard case let .waitingForDirection(held) = state else { return nil }
        state = .idle; return held
    }
}

protocol LoomSwipeWheelHost: AnyObject {
    associatedtype WheelEvent
    associatedtype HeldWheelEvent
    var revealWheel: LoomSwipeWheel<HeldWheelEvent> { get set }
    var revealWheelCandidate: Element? { get set }
    var requiresHorizontalRevealStart: Bool { get }
    var allowsRevealDirection: ((CGFloat) -> Bool)? { get }
    var isRevealScrollInverted: Bool { get }
    var isRevealActive: Bool { get }
    var isRevealOpen: Bool { get }
    var revealedElement: Element? { get }
    func revealScrollDelta(_ event: WheelEvent) -> CGPoint
    func heldRevealScroll(_ event: WheelEvent, at point: CGPoint) -> HeldWheelEvent
    func revealElement(at point: CGPoint) -> Element?
    func beginReveal(_ element: Element, direction: CGFloat) -> Bool
    func updateReveal(translation: CGFloat, velocity: CGFloat?)
    func endReveal(translation: CGFloat, velocity: CGFloat?, cancelled: Bool)
    func closeReveal(animated: Bool)
    func revealScrollStarted()
    func claimRevealScroll(_ event: WheelEvent)
    func replayRevealScroll(_ held: HeldWheelEvent)
}

extension LoomSwipeWheelHost {
    func revealScrollWheel(_ event: WheelEvent, phase: LoomEventPhase, momentum: LoomEventPhase, at point: CGPoint?) -> Bool {
        let d = revealScrollDelta(event)
        let input = LoomRevealInput(state: revealWheel.binding, phase: UInt64(phase.rawValue), momentum: UInt64(momentum.rawValue), dx: d.x, dy: d.y,
                                    horizontal: requiresHorizontalRevealStart, inverted: isRevealScrollInverted, pointed: point != nil)
        let probe = loom_reveal_probe(input)
        if probe.close_first { closeReveal(animated: true) }
        let row = probe.hit ? point.flatMap { revealElement(at: $0) } : revealWheelCandidate
        let r = loom_reveal_turn(input, row != nil, row?.rightToLeft ?? false, row === revealedElement, isRevealActive, isRevealOpen)
        if probe.replace { revealWheelCandidate = row }
        if !r.keep { revealWheelCandidate = nil }
        if r.direction != 0 {
            guard let row, r.check == 0 || allowsRevealDirection?(r.check) != false, beginReveal(row, direction: r.direction) else { revealWheel.reset(); return false }
            revealScrollStarted()
        }
        if r.hold, let point { revealWheel.hold(heldRevealScroll(event, at: point)) }
        if r.replay, let held = revealWheel.release() { replayRevealScroll(held) }
        revealWheel.apply(r.state)
        if r.update { updateReveal(translation: r.translation, velocity: nil) }
        if r.end { endReveal(translation: r.translation, velocity: nil, cancelled: r.cancel) }
        if r.claim { claimRevealScroll(event) }
        if r.close { closeReveal(animated: true) }
        return r.used
    }
}
