enum ModalInteractionPolicy {
    enum CenterBranch: Equatable { case anchored, fullScreen, centered }
    enum LocalMonitorMask: Equatable { case keyDown, keyDownAndLeftMouseDown }

    static func passive(preserveFocus: Bool) -> Bool { preserveFocus }
    static func blocksScroll(redirectsMouse: Bool) -> Bool { !redirectsMouse }
    static func blocksInput(isClosing: Bool, preserveFocus: Bool) -> Bool { !isClosing && !preserveFocus }
    static func normalizedPresentation(visualEffect: Bool, contentBelow: Bool, redirectsMouse: Bool, preserveFocus: Bool) -> (visualEffect: Bool, contentBelow: Bool, redirectsMouse: Bool, releasesPointerLock: Bool) {
        guard !preserveFocus else { return (false, false, false, false) }
        return (visualEffect, contentBelow, redirectsMouse, true)
    }
    static func centerBranch(fullScreen: Bool, contentBelow: Bool, hasSheet: Bool, hasAnchor: Bool) -> CenterBranch {
        if !fullScreen && !contentBelow && (hasSheet || hasAnchor) { return .anchored }
        return fullScreen ? .fullScreen : .centered
    }
    static func resizeBranch(hasAnchor: Bool) -> Bool { hasAnchor }
    static func eventBindingPlan(inputBound: Bool, hasOverlayPresentation: Bool, hasWindow: Bool, passive: Bool, redirectsMouse: Bool, anchored: Bool) -> (installWindowCloseObserver: Bool, tryWindowEscapeHandler: Bool, localMonitorMask: LocalMonitorMask?) {
        guard !inputBound else { return (false, false, nil) }
        let installWindowCloseObserver = !hasOverlayPresentation && hasWindow
        if passive { return (installWindowCloseObserver, false, nil) }
        return (installWindowCloseObserver, !redirectsMouse && !anchored && hasWindow, redirectsMouse ? .keyDownAndLeftMouseDown : .keyDown)
    }
    static func footerHeight(contentBelow: Bool, isClosing: Bool, height: Double, sameAsContent: Bool, isSameOrDetached: Bool) -> Double? {
        guard !contentBelow && !isClosing && height.isFinite && !sameAsContent && isSameOrDetached else { return nil }
        return max(0, height)
    }
    static func canStartClose(isClosing: Bool) -> Bool { !isClosing }
    static func shouldTryCloseMorph(isCommon: Bool) -> Bool { isCommon }
    static func shouldDelayCloseFinish(duration: Double) -> Bool { duration > 0 }
}
