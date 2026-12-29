import CLoomBridge
import Foundation
import LoomCore

struct LoomLensState: Equatable {
    let frame: CGRect
    let progress: CGFloat
    let size: CGSize
    let scale: CGFloat
    let restingOpacity: CGFloat
    let restingTint: LoomColor?
    let sources: [CGRect]

    init?(frame: CGRect, progress: CGFloat, size: CGSize, scale: CGFloat, restingTint: LoomColor?, sources: [CGRect]) {
        let reading = loom_lens_reading(.init(frame), progress, scale)
        guard reading.valid else { return nil }
        self.frame = frame
        self.progress = reading.progress
        self.size = size
        self.scale = reading.scale
        restingOpacity = reading.resting_opacity
        self.restingTint = restingTint
        self.sources = sources
    }

    var needsSurface: Bool { loom_lens_visible(.init(frame), progress) }

    func showsRestingBackdrop(blurRadius: CGFloat) -> Bool { loom_lens_visible(.init(frame), blurRadius) }

    func renderBounds(in bounds: CGRect, outset: CGFloat) -> CGRect {
        loom_lens_render_bounds(.init(bounds), .init(frame), outset).tokenRect
    }
}

struct LoomLensChange {
    let previous: LoomLensState?
    let next: LoomLensState

    var openingFrame: CGRect { previous?.frame ?? next.frame }
    var openingProgress: CGFloat { previous?.progress ?? 0 }
    var openingRestingOpacity: CGFloat { (previous ?? next).restingOpacity }
    var restingOpacity: CGFloat { next.restingOpacity }
}

struct LoomLensStage {
    enum Removal: Equatable {
        case keep
        case now
        case after(TimeInterval)
    }

    private var plan = LoomLensStagePlan()
    var generation: Int { plan.generation }
    private(set) var state: LoomLensState? {
        didSet {
            plan = loom_lens_advance(plan, state != nil, Double(state?.progress ?? 0))
        }
    }

    mutating func advance(to next: LoomLensState) -> LoomLensChange? {
        guard next != state else { return nil }
        let change = LoomLensChange(previous: state, next: next)
        state = next
        return change
    }

    mutating func reset() {
        state = nil
    }

    func surfaceRemoval(duration: TimeInterval, hasSurface: Bool) -> Removal {
        let removal = loom_lens_removal(plan, duration, hasSurface)
        return removal.delayed ? .after(duration) : removal.now ? .now : .keep
    }

    func removesSurface(scheduledIn generation: Int) -> Bool {
        loom_lens_removes(plan, generation)
    }
}

struct LoomLensMask: Equatable {
    let outer: CGRect
    let hole: CGRect
    let cornerRadius: CGFloat

    init(bounds: CGRect, frame: CGRect) {
        let mask = loom_lens_mask(.init(bounds), .init(frame))
        outer = mask.outer.tokenRect
        hole = frame
        cornerRadius = mask.corner_radius
    }
}

struct LoomLensPortalPlacement: Equatable {
    let position: CGPoint
    let magnification: CGFloat

    init(source: CGRect, center: CGPoint, lens: CGRect, progress: CGFloat) {
        magnification = 1 + 0.1 * progress
        position = CGPoint(x: center.x + (source.midX - center.x) * magnification - lens.minX,
                           y: center.y + (source.midY - center.y) * magnification - lens.minY)
    }
}
