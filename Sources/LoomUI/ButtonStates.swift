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

#if !LOOM_NO_SWIFT_ENGINE
extension Renderer {
    static func stateTarget(_ e: Element) -> Element? {
        var p: Element? = e
        while let x = p {
            if LoomButtonStatePlan.isInteractiveTarget(isButton: x.kind == .button, hasOnTap: x.style.onTap != nil) { return x }
            p = x.parent
        }
        return nil
    }

    func stateContent(_ e: Element) -> (image: String?, tint: CGColor?) {
        let s = e.style
        guard s.hasStateContent, let t = Renderer.stateTarget(e) else { return (nil, nil) }
        statefulTargets.add(t)
        guard !t.style.disabled else { return (nil, nil) }
        if pressTarget === t {
            if !s.pressImage.isEmpty { return (s.pressImage, nil) }
            return (nil, s.pressTint.flatMap { theme.colorOrNil($0) })
        }
        if hoverTarget === t {
            if !s.hoverImage.isEmpty { return (s.hoverImage, nil) }
            return (nil, s.hoverTint.flatMap { theme.colorOrNil($0) })
        }
        return (nil, nil)
    }

    func prepareState(_ l: LoomLayer, _ e: Element) {
        guard LoomButtonStatePlan.shouldPrepareState(hasStateContent: e.style.hasStateContent, layerHasState: l.hasState) else { return }
        let state = stateContent(e)
        if let i = l as? ImageLayer {
            i.stateImage = state.image
            i.stateTint = state.tint
        } else if let t = l as? TextLayer {
            t.stateColor = state.tint
        }
    }

    func applyStateContent(_ t: Element?) {
        guard let t = t else { return }
        func visit(_ e: Element) {
            if e.style.hasStateContent, Renderer.stateTarget(e) === t, let l = e.renderObject as? LoomLayer {
                LoomLayerTransaction.still {
                    prepareState(l, e)
                    l.configure(e, theme: theme)
                }
            }
            e.children.forEach(visit)
        }
        visit(t)
    }
}
#endif
