import CLoomBridge
import LoomCore
import Foundation
import LoomCoreAnimation

struct ModalMorphRun {
    struct Finish: Equatable {
        let showsModal: Bool, removesBubble: Bool
    }

    let opening: Bool, landsLive: Bool
    private(set) var isFinished = false
    private var motion: ModalMotion?
    private var generation = 0

    init(opening: Bool, landsLive: Bool) {
        (self.opening, self.landsLive) = (opening, landsLive)
    }

    static func movesContent(of size: CGSize) -> Bool {
        loomRustControls ? loom_nav_moves(size.width, size.height) : size.width >= 1 && size.height >= 1
    }

    static func canStart(reducesMotion: Bool, hasContent: Bool, control: CGRect, modal: CGRect) -> Bool {
        loomRustControls ? loom_nav_morph(reducesMotion, hasContent, .init(control), .init(modal)) : !reducesMotion && hasContent && control.width >= 1 && control.height >= 1 && modal.width >= 1 && modal.height >= 1
    }

    var isOpening: Bool { opening && !isFinished }
    private var finishesByItself: Bool { opening || landsLive }

    mutating func play(_ motion: ModalMotion) -> Int {
        self.motion = motion
        generation += 1
        return generation
    }

    func retargeted(to modal: CGRect, springs: ModalMotion.Springs, elapsed: () -> Double) -> ModalMotion? {
        guard isOpening, let motion, motion.canRetarget(to: modal) else { return nil }
        return motion.retargeted(to: modal, at: elapsed(), springs: springs)
    }

    enum Stop: UInt8 { case outdated, waits, finishes }

    func stopped(_ generation: Int) -> Stop {
        if loomRustControls { return Stop(rawValue: loom_nav_stop(generation, self.generation, opening, landsLive)) ?? .outdated }
        guard generation == self.generation else { return .outdated }
        return finishesByItself ? .finishes : .waits
    }

    mutating func finish() -> Finish? {
        guard !isFinished else { return nil }
        isFinished = true
        return Finish(showsModal: opening, removesBubble: finishesByItself)
    }

    mutating func cancel() -> Finish? {
        generation += 1
        return finish()
    }
}
