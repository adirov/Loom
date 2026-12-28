import Foundation
import LoomCore

struct LoomAccessibilityGroupContext: Equatable {
    let voiceOver: Bool, segmentParent: ObjectIdentifier?
}

extension LoomView: LoomAccessibilityHost {
    func hasNativeView(_ e: Element) -> Bool { nativeView(for: e) != nil }

    func hasOwnParts(_ e: Element) -> Bool {
        let live = rustPage?.isLive == true
        switch e.kind {
        case .segments: return e.style.overlapping && (live || e.renderObject is SegmentsLayer)
        case .timePicker: return live || e.renderObject is TimePickerLayer
        case .keyEntry: return live || e.renderObject is KeyEntryLayer
        case .codeField: return live || e.renderObject is CodeFieldLayer
        case .tokenField: return natives[ObjectIdentifier(e)] is LoomTokenFieldControl
        case .searchField: return natives[ObjectIdentifier(e)] is LoomSearchFieldControl
        default: return false
        }
    }

    func offersTextActions(_ e: Element) -> Bool { textBox(e)?.actions.isEmpty == false && LoomTextActionRules.handler(of: e) != nil }

    func styledText(_ e: Element) -> LoomAccessibilityText? {
        if rustDeferredLayout, LoomHostText.id(e.style.spans) != nil { e.textLayout = textBox(e) }
        if let box = e.textLayout as? TextBox, box.key.host != nil { return (box.string, box.links) }
        guard TextSystem.hasMarkup(e) else { return nil }
        let markup = TextSystem.markup(e)
        return (markup.string as NSString, markup.links)
    }

    func secretText(_ e: Element) -> String? { textSystem.secretText(for: e.style.secretText, format: e.style.secretFormat) }

    func shownControl(_ e: Element) -> LoomShownControl? {
        guard rustPage?.isLive != true else { return nil }
        switch e.renderObject {
        case let layer as StepSliderLayer: return .step(layer.current)
        #if !LOOM_NO_SWIFT_ENGINE
        case let layer as ChartLayer: return .chart(layer.effectiveType, seriesCount: layer.data.series.count)
        case let layer as ChartPreviewLayer: return .chartPreview(layer.range, zoomed: layer.isPieZoomed)
        case let layer as ChartLegendLayer: return .chartLegend(layer.series, visible: layer.visibleMask)
        #endif
        default: return nil
        }
    }
}

extension LoomView {
    func adjust(_ e: Element?, up: Bool) -> Bool {
        guard let e, takesAccessibilityAdjust(e), !e.style.hidden, let action = e.style.onAccessibilityAdjust else { return false }
        runtime.perform(action: action, on: e, arguments: [.bool(up)])
        updateNow(); return true
    }

    func step(_ e: Element?, up: Bool) -> Bool {
        if let e, e.kind == .stepSlider { return stepSlider(e, by: up ? 1 : -1) }
        guard let e = e, e.takesSliderSteps, !isBusy(e) else { return false }
        if let next = LoomSliderStep.value(from: e.style.value, by: up ? 1 : -1, style: e.style) { setSlider(e, next) }
        updateNow(); return true
    }

    func customActions(for e: Element) -> [LoomAccessibilityAction] {
        let moves = reorderActions(for: e)
        let list = LoomAccessibilityActions(for: e, moves: moves?.actions ?? [], charts: e.kind == .chartPreview && shownControl(e) == nil ? [] : chartSteps(for: e))
        let actions = list.actions(controls: sliderActions(for: e) + segmentActions(for: e)) { [weak self, weak e, weak row = list.row, weak group = moves?.group] command, name in
            guard let self, let e else { return false }
            switch command {
            case let .move(offset): return group.map { self.accessibilityMove($0, by: offset) } ?? false
            case let .swipe(id, action):
                guard let row, self.isAttached(row), row.style.onReveal == action,
                      let swipe = LoomSwipeAction.labels(for: e, excluding: LoomNamedAction.offered(by: e)),
                      swipe.row === row, swipe.options.contains(where: { $0.id == id && $0.title == name }) else { return false }
                self.runtime.perform(action: action, on: row, arguments: [.string(id)])
            case let .chart(step): return self.performChartStep(step, on: e)
            case let .named(named):
                guard named.isOffered(by: e), !self.wantsAccessibilityRowProxy(e) || self.isMountedAccessibilityRowProxy(e) else { return false }
                self.runtime.perform(action: named.action, on: e, arguments: [.int(named.index)])
            }
            return true
        }
        return availableActions(actions, for: e)
    }

    func availableActions(_ actions: [LoomAccessibilityAction], for e: Element) -> [LoomAccessibilityAction] {
        guard runtime.hasBusy else { return actions }
        return actions.map { action in LoomAccessibilityAction(name: action.name) { [weak e] in e?.isInBusySubtree != true && action.handler() } }
    }

    func sliderActions(for e: Element) -> [LoomAccessibilityAction] {
        guard e.takesSliderSteps, e.style.step != nil else { return [] }
        return [
            LoomAccessibilityAction(name: localizedAction("VoiceOver.Common.Up", "Up")) { [weak self, weak e] in self?.step(e, up: true) ?? false },
            LoomAccessibilityAction(name: localizedAction("VoiceOver.Common.Down", "Down")) { [weak self, weak e] in self?.step(e, up: false) ?? false },
        ]
    }

    func segmentActions(for e: Element) -> [LoomAccessibilityAction] {
        guard e.kind == .segments, !e.style.disabled else { return [] }
        let options = LoomSegmentOption.read(e.style.steps)
        return (e.style.steps.asList ?? []).enumerated().map { index, title in
            LoomAccessibilityAction(name: options[index].title) { [weak self, weak e] in
                guard let self, let e, !e.style.disabled, !e.style.hidden, let titles = e.style.steps.asList, titles.indices.contains(index), titles[index] == title else { return false }
                self.pickSegment(e, index, changed: index != LoomSegmentSelection.index(of: e.style.value, count: options.count, overlapping: e.style.overlapping))
                return true
            }
        }
    }

    func performChartStep(_ step: ChartAccessibility.Step, on e: Element) -> Bool {
        #if !LOOM_NO_SWIFT_ENGINE
        if case let .series(index) = step, let ids = (e.renderObject as? ChartLegendLayer)?.toggle(index: index) { applyChartVisible(e, ids); return true }
        if let next = (e.renderObject as? ChartPreviewLayer)?.take(step) { applyChartRange(e, next); return true }
        #endif
        return false
    }
}
