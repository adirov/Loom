import Foundation
import LoomCore

extension LoomSegmentsTransition {
    var lens: LoomLensAnimation {
        switch self {
        case .immediate, .easeOut: return .immediate
        case let .spring(d): return .spring(duration: d)
        }
    }
}

public enum LoomSegmentsLens {
    public static var enabled: () -> Bool = { !LoomView.input.reducesTransparency }
}

final class LoomSegmentsStage {
    let viewport = LoomLensLayers.plain()
    let selection = LoomLensLayers.plain()

    init() {
        selection.isHidden = true
        selection.masksToBounds = true
        selection.loomContinuousCorners = true
        selection.edgeAntialiasingMask = []
        viewport.addSublayer(selection)
    }
}

final class SegmentsLayer: LoomLayer {
    let stage = LoomSegmentsStage()
    private var state = LoomSegmentsState()
    var accessibilityTabs: [String: LoomSegmentAccessibilityItem] = [:]

    override func commonInit() {
        super.commonInit()
        masksToBounds = false
        addSublayer(stage.viewport)
    }

    var selectedIndex: Int? { state.selectedIndex }
    var controlHeight: CGFloat { current.layout.controlHeight }
    var slotFrames: [CGRect] { current.slots }
    private var compactStyle: LoomCompactSegmentStyle? { state.layout.compactStyle }

    private var current: LoomSegmentsState {
        var state = state
        state.layout.bounds = bounds
        return state
    }

    override func configure(_ e: Element, theme: LoomTheme) {
        let s = e.style
        let box = e.textLayout as? SegmentsBox
        let key = box?.key ?? LoomSegmentsLabels(e, themed: nil)
        let index = LoomSegmentSelection.index(of: s.value, count: key.titles.count, overlapping: s.overlapping)
        let inks = LoomSegmentsInks(backdrop: s.backdrop, darkTheme: theme.isDark)
        let color = inks.isWhite ? LoomTheme.rgb(0xFFFFFF) : theme.color(.token("text"), default: "text")
        let tint = LoomTheme.faded(color, to: inks.pillAlpha)
        state.layout.bounds = bounds
        let (restarts, change) = state.follow(s.steps, overlapping: s.overlapping, index: index, count: key.titles.count)
        perform(change)
        state.layout = LoomSegmentsLayout(bounds: bounds, labelSizes: box?.sizes ?? Array(repeating: .zero, count: key.titles.count), style: s, rightToLeft: e.rightToLeft, compactStyle: key.compactStyle)
        LoomLayerTransaction.still {
            let selection = stage.selection
            selection.cornerRadius = max(0, (controlHeight - state.layout.selectionInset * 2) / 2)
            let selectionColor = compactStyle.map { theme.color($0.selection, default: "surface") } ?? tint
            if selection.backgroundColor != selectionColor { selection.backgroundColor = selectionColor }
            if let compactStyle {
                backgroundColor = theme.color(compactStyle.track, default: "surface")
                cornerRadius = controlHeight / 2
            }
        }
        perform(state.apply(index: index, position: s.position, count: key.titles.count, resets: restarts,
                            clears: LoomSegmentSelection.allowsNone(s.value, overlapping: s.overlapping)))
    }

    private func perform(_ change: LoomSegmentsState.Change) {
        switch change {
        case .none: return
        case let .layout(transition): updateLayout(transition)
        case let .selection(position, animated): setSelection(position: position, animated: animated)
        }
    }

    override func layoutContent() {
        updateLayout(.immediate)
    }

    private func setSelection(position: CGFloat, animated: Bool) {
        let movement = state.select(position, animated: animated, now: LoomHostClock.now, reduceMotion: LoomView.input.reducesMotion)
        if movement.transition == .immediate { stage.selection.removeAllAnimations() }
        updateLayout(movement.transition)
    }

    func updateLayout(_ transition: LoomSegmentsTransition) {
        let size = bounds.size
        let arrangement = LoomSegmentsArrangement(&state, bounds: bounds, scale: contentsScale)
        LoomLayerTransaction.still {
            let viewport = stage.viewport, selection = stage.selection
            viewport.frame = CGRect(origin: .zero, size: size)
            viewport.masksToBounds = arrangement.scrolls
            viewport.cornerRadius = arrangement.viewportRadius
            if let frame = arrangement.pill {
                let shown = LoomSegmentsArrangement.transition(transition, appears: selection.isHidden)
                selection.isHidden = false
                movePill(to: frame, transition: shown)
            } else {
                selection.isHidden = true
            }
        }
    }

    private func movePill(to frame: CGRect, transition: LoomSegmentsTransition) {
        let pill = stage.selection
        if transition == .immediate, pill.frame == frame, state.keepsSettling(now: LoomHostClock.now) { return }
        let model = LoomSegmentsPillMotion.Place(origin: pill.position, size: pill.bounds.size)
        LoomLensLayers.run(LoomSegmentsPillMotion(to: frame, model: model, shown: LoomLensLayers.shown(pill), transition: transition), on: pill)
    }

    func isAccessibilitySelected(id: String, index: Int) -> Bool {
        state.isSelected(id: id, index: index)
    }
}
