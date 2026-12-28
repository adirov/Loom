import LoomCore

extension Element {
    var defaultHoverFeedback: Bool { LoomButtonStatePlan.defaultHoverFeedback(hoverFallback: LoomView.buttonHoverFallback, defaultFeedback: defaultFeedback) }

    var defaultFeedback: Bool {
        LoomButtonStatePlan.defaultFeedback(enabled: LoomView.buttonFeedback, disabled: style.disabled, isButton: kind == .button, hasOnTap: style.onTap != nil, role: style.accessibilityRole)
    }
}

extension LoomPageLayers {
    func stateBackground(_ e: Element, pressed on: Bool, hovered: Bool) -> CGColor? {
        if on, let press = e.style.pressColor { return theme.color(press, default: "highlight") }
        if hovered, !e.style.disabled, let hover = e.style.hoverColor ?? (e.defaultHoverFeedback && e.style.pressColor == nil ? .token("highlight") : nil), let c = theme.colorOrNil(hover) { return c }
        if LoomButtonStatePlan.skipsBackgroundForControl(isSlider: e.kind == .slider, isProgress: e.kind == .progress, isStepSlider: e.kind == .stepSlider) { return nil }
        return theme.colorOrNil(e.style.background) ?? (e.renderObject as? LoomLayer)?.groupBackground
    }
}
