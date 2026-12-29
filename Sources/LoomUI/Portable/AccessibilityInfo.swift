import Foundation
import LoomCore

struct LoomAccessibilityInfo: Equatable {
    var role: LoomAccessibilityRole, label: String, value: LoomAccessibilityValue? = nil, help: String? = nil, enabled: Bool
}

enum LoomShownControl {
    case step(Int)
    case chart(ChartType, seriesCount: Int)
    case chartPreview(ClosedRange<Double>, zoomed: Bool)
    case chartLegend([ChartSeries], visible: [Bool])
}

protocol LoomAccessibilityHost: AnyObject {
    var runtime: LoomRustSession { get }
    var trust: LoomTrust { get }
    var readsSensitive: Bool { get }
    func isInteractive(_ e: Element) -> Bool
    func hasNativeView(_ e: Element) -> Bool
    func hasOwnParts(_ e: Element) -> Bool
    func offersTextActions(_ e: Element) -> Bool
    func styledText(_ e: Element) -> LoomAccessibilityText?
    func secretText(_ e: Element) -> String?
    func shownControl(_ e: Element) -> LoomShownControl?
}

private struct LoomAccessibilityHostReader<Host: LoomAccessibilityHost>: LoomAccessibilityReader {
    let host: Host

    var hasAdjustables: Bool { host.runtime.hasAdjustables }
    var readsSensitive: Bool { host.readsSensitive }
    func pressAction(for e: Element) -> Int32? { host.accessibilityPressAction(for: e) }
    func isReadable(_ e: Element) -> Bool { host.hasNativeView(e) }
    func offersTextActions(_ e: Element) -> Bool { host.offersTextActions(e) }
    func styledText(_ e: Element) -> LoomAccessibilityText? { host.styledText(e) }
    func secretText(_ e: Element) -> String? { host.secretText(e) }

    func readsParts(of _: Element) -> Bool { true }

    func shownChoice(_ e: Element) -> Bool { e.style.value != 0 }

    func shownStep(_ e: Element, count: Int) -> Int {
        guard case let .step(index) = host.shownControl(e) else { return LoomStepSliderGeometry.index(of: e.style.value, count: count) }
        return index
    }

    func shownChart(_ e: Element) -> ChartAccessibility {
        switch (e.kind, host.shownControl(e)) {
        case let (.chartPreview, .chartPreview(range, _)): return ChartAccessibility(range: range)
        case let (.chartLegend, .chartLegend(series, visible)): return ChartAccessibility(series: series, visible: visible)
        case let (.chart, .chart(type, count)): return ChartAccessibility(options: ChartOptions.parse(e.style.chartOptions), type: type, seriesCount: count)
        default: return ChartAccessibility(unmounted: e)
        }
    }

    func fieldValue(_ e: Element) -> String? {
        let text = e.style.text
        guard e.kind == .tokenField else { return e.style.secure ? nil : text }
        return (LoomInputToken.list(e.style.steps).map(\.title) + (text.isEmpty ? [] : [text])).joined(separator: ", ")
    }
}

extension LoomAccessibilityHost {
    func accessibilityPressAction(for element: Element) -> Int32? { element.accessibilityPressAction(trust: trust) }

    private var reader: LoomAccessibilityHostReader<Self> { LoomAccessibilityHostReader(host: self) }

    func accessibilityRole(for e: Element) -> LoomAccessibilityRole? { reader.role(of: e) }

    func text(of e: Element, parsed: NSString? = nil) -> String { reader.text(of: e, parsed: parsed) }

    func accessibilityTextLinks(_ e: Element) -> LoomAccessibilityText? { e.kind == .text ? styledText(e) : nil }

    func singleLink(_ e: Element) -> String? { e.singleLink(in: accessibilityTextLinks(e)) }

    func label(for e: Element) -> String { accessibilityInfo(for: e, prefix: "").label }

    func accessibilityInfo(for e: Element, prefix: String) -> LoomAccessibilityInfo {
        var parsedText: NSString?
        var role = reader.role(of: e, parsedText: &parsedText) ?? (e.style.onTap == nil ? .group : .button)
        if e.kind == .image, !e.style.checkmark.isEmpty { role = LoomAccessibilityRole(named: e.style.accessibilityRole) ?? .checkBox }
        let spoken = reader.spoken(e, role: role, parsed: parsedText)
        if let state = spoken.state { role = state }
        var info = LoomAccessibilityInfo(role: role == .toggle ? .checkBox : role, label: spoken.label, value: spoken.value.map { .text($0) }, help: spoken.help.isEmpty ? nil : spoken.help, enabled: !e.style.disabled)
        if let isOn = spoken.isOn { (info.label, info.value) = (spoken.labelWithValue, .state(isOn)) }
        if info.value == nil, let number = spoken.number { info.value = .number(number) }
        if e.kind == .text, info.value == nil, role == .staticText { info.value = .text(info.label) }
        info.label = LoomSpokenView.prefixed(info.label, with: prefix, isContent: spoken.isContent)
        return info
    }

    func valueWhileBusy(_ value: LoomAccessibilityValue?, of e: Element, loading: String) -> LoomAccessibilityValue? {
        guard runtime.hasBusy, e.isInBusySubtree, isInteractive(e) else { return value }
        return LoomAccessibilityValue.whileBusy(value, loading: loading)
    }
}
