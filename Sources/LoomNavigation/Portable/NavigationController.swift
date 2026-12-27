import Foundation
import LoomCore
import LoomCoreAnimation
import LoomGeometry

public final class LoomNavigationController<Screen: AnyObject> {
    public let stage: LoomNavigationStage
    private var state: ScreenNavigation<Screen>
    public var screens: [Screen] { state.stack.screens }
    public var displayed: Screen { state.displayed }
    public var previous: Screen? { state.previous }
    public var locked: Bool {
        get { state.isLocked }
        set { state.isLocked = newValue }
    }
    private let swipe = LoomSwipeBack()
    private var interaction: (active: LoomPage<LoomHost>, previous: LoomPage<LoomHost>)?
    public var onDisplay: ((Screen) -> Void)?

    private var focus = ScreenFocus()

    public init(root: Screen) {
        state = ScreenNavigation(root: root)
        stage = LoomNavigationStage(frame: .zero)
    }

    public func setRoot(_ screen: Screen) {
        if let root = screens.first, root !== screen { remove(root) }
        insert(screen, at: 0)
    }

    public func insert(_ screen: Screen, at index: Int) { state.stack.insert(screen, at: index) }

    @discardableResult
    public func remove(_ screen: Screen) -> Bool {
        guard state.stack.remove(screen) else { return false }
        forgetFocus(for: screen)
        return true
    }

    @discardableResult
    public func truncate(to count: Int) -> [Screen] {
        let removed = state.stack.truncate(to: count)
        for screen in removed { forgetFocus(for: screen) }
        return removed
    }

    public func push(_ screen: Screen) { insert(screen, at: screens.count) }

    @discardableResult
    public func pop() -> Screen? {
        guard let screen = state.stack.pop() else { return nil }
        forgetFocus(for: screen)
        return screen
    }

    @discardableResult
    public func replace(with screen: Screen, above root: Screen) -> [Screen] {
        let removed = state.stack.replace(with: screen, above: root)
        for screen in removed { forgetFocus(for: screen) }
        return removed
    }

    @discardableResult
    public func popToRoot() -> [Screen] { truncate(to: 1) }

    public func beginSwipe<View: LoomHost>(active: LoomPage<View>, previous: LoomPage<View>, distanceThreshold: Bool) {
        locked = true
        stage.swipeBackUsesDistanceThreshold = distanceThreshold
        interaction = (active.hosted, previous.hosted)
        swipe.begin(on: stage, active: active, previous: previous)
    }

    public func trackSwipe(_ delta: CGFloat, geometry: LoomStageGeometry) -> CGFloat {
        guard let pair = interaction else { return 0 }
        return swipe.update(on: stage, delta: delta, geometry: geometry, active: pair.active.view, activeMetrics: pair.active.metrics,
                            previous: pair.previous.view, previousMetrics: pair.previous.metrics)
    }

    public func cancelSwipe(geometry: LoomStageGeometry, duration: TimeInterval, curve: LoomStageCurve?, animated: Bool) {
        guard let pair = interaction else { return }
        interaction = nil
        locked = false
        let hidden = previous
        swipe.cancel(on: stage, geometry: geometry, active: pair.active.view, activeMetrics: pair.active.metrics,
                     previous: pair.previous.view, previousMetrics: pair.previous.metrics, duration: duration, curve: curve,
                     animated: animated, previousStillHidden: { [weak self, weak hidden] in self?.displayed !== hidden })
    }

    public var interactiveX: CGFloat? { interaction.map { stage.logicalX(of: $0.previous.view) } }

    public func display<View: LoomHost>(_ screen: Screen, page: LoomPage<View>, replacing outgoing: LoomPage<View>?, push: Bool,
                                        geometry: LoomStageGeometry, duration: TimeInterval, interactiveX: CGFloat?,
                                        updateHeaders: () -> Void, departed: @escaping () -> Void, arrived: @escaping () -> Void,
                                        cleanup: @escaping () -> Void) {
        let turn = state.begin(screen)
        let commit = {
            self.state.show(turn)
            self.onDisplay?(screen)
        }
        let finish = { [weak self] in
            defer { cleanup() }
            guard let self, self.state.isCurrent(turn) else { return }
            arrived()
            self.state.unlock(after: turn)
        }
        defer {
            if interaction != nil {
                interaction = nil
                swipe.removeUnderlays()
            }
        }
        guard let outgoing else {
            stage.attach(page.view)
            commit()
            departed()
            finish()
            updateHeaders()
            return
        }
        let plan = LoomTransitionPlan(isPush: push, geometry: geometry, incoming: page.metrics, outgoing: outgoing.metrics,
                                      outgoingX: stage.logicalX(of: outgoing.view), interactiveX: interactiveX)
        stage.transition(isPush: push, incoming: page, outgoing: outgoing, plan: plan, motion: geometry.motion(base: duration),
                         interactive: interactiveX != nil, commit: commit, updateHeaders: updateHeaders,
                         outgoingFinished: { [weak self] _ in
                             guard let self, self.state.hasLeft(turn) else { return }
                             departed()
                         }, incomingFinished: { _ in finish() })
    }

    public func rememberFocus(for screen: Screen, in page: LoomHost, window: LoomHostWindow) {
        focus.remember(LoomFocusReturn(window.focusTarget, host: window.focusedHost), for: screen, page: page)
    }

    public func forgetFocus(for screen: Screen) { focus.forget(screen) }

    public func restoreFocus(for screen: Screen, in page: LoomHost, window: LoomHostWindow, over usual: LoomFocusTarget?) {
        guard let field = focus.take(for: screen, page: page, in: window) else { return }
        let chosen = window.focusTarget !== usual && LoomFocusReturn(window.focusTarget, host: window.focusedHost).isField(of: page)
        if !chosen { _ = window.focus(field) }
    }
}

extension LoomNavigationController {
    public func push(contentsOf pages: [Screen], display: (Screen) -> Void = { _ in }) {
        guard let last = pages.last else { return }
        for page in pages { push(page) }
        LoomStageTransaction.still { display(last) }
    }
}
