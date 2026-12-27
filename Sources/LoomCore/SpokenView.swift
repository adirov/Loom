import Foundation

package enum LoomAccessibilityValue: Equatable {
    case text(String), number(Double), state(Bool)

    package static func whileBusy(_ value: Self?, loading: String) -> Self? {
        switch value {
        case .number, .state: return value
        case let .text(text) where !text.isEmpty: return .text(text + ", " + loading)
        case .text, nil: return .text(loading)
        }
    }
}

public struct LoomSpokenView: Equatable {
    public var label: String, value: String? = nil, number: Double? = nil, isOn: Bool? = nil
    public var help: String, state: LoomAccessibilityRole? = nil
    public var isContent = false

    public var labelWithValue: String { [label, value ?? ""].filter { !$0.isEmpty }.joined(separator: ", ") }

    public var foldedTextLabel: String { label == value ? value ?? label : labelWithValue }

    public static func inheritedLabel(_ label: String, isButton: Bool, from parent: @autoclosure () -> String) -> String {
        label.isEmpty && !isButton ? parent() : label
    }

    public static func prefixed(_ label: String, with prefix: String, isContent: Bool = true) -> String {
        !prefix.isEmpty && isContent ? "\(prefix), \(label)" : label
    }

    public func numericRange(for element: Element, step: @autoclosure () -> Int) -> (value: Double, low: Double, high: Double)? {
        if element.kind == .stepSlider { return (Double(step()), 0, Double(max(0, element.style.stepCount - 1))) }
        guard let number else { return nil }
        return element.kind == .slider ? (number, element.style.minValue, element.style.maxValue) : (number, 0, 1)
    }
}

public struct LoomSegmentAccessibility: Equatable {
    public struct Item: Equatable {
        public let id: String, title: String, isSelected: Bool

        public init(id: String, title: String, isSelected: Bool) {
            (self.id, self.title, self.isSelected) = (id, title, isSelected)
        }
    }

    public let groupLabel: String?, groupValue: String, items: [Item]

    public init(of element: Element) {
        let s = element.style
        let options = LoomSegmentOption.read(s.steps)
        let picked = LoomSegmentSelection.index(of: s.value, count: options.count, overlapping: s.overlapping)
        groupLabel = s.accessibilityLabel.isEmpty ? nil : s.accessibilityLabel
        groupValue = picked.map { options[$0].title } ?? ""
        items = options.enumerated().map { Item(id: $0.element.id, title: $0.element.title, isSelected: $0.offset == picked) }
    }
}

public extension LoomAccessibilityReader {
    func spoken(_ e: Element, role: LoomAccessibilityRole, parsed: NSString? = nil) -> LoomSpokenView {
        let style = e.style, explicit = givenValue(of: e), given = explicit == .null ? nil : explicit.text
        var view = LoomSpokenView(label: style.accessibilityLabel, help: style.accessibilityHelp)
        func name(_ text: @autoclosure () -> String) { if view.label.isEmpty { view.label = text() } }
        switch e.kind {
        case .text where style.accessibilityRole == "staticTextValue":
            view.value = given ?? text(of: e)
        case .text:
            name(text(of: e, parsed: parsed))
            let state = explicit.spokenState(selected: style.accessibilitySelected)
            if role.holdsState, state.isOn != nil { (view.isOn, view.value) = state } else { view.value = given }
        case .toggle:
            name(e.children.first.map { $0.style.accessibilityRole == "sensitive" && !readsSensitive ? "" : text(of: $0) } ?? "")
            (view.isOn, view.value) = (shownChoice(e), explicit.asString)
        case .image where !style.checkmark.isEmpty:
            (view.isOn, view.value) = (style.value != 0, explicit.asString)
        case .slider, .progress:
            (view.number, view.value) = (style.value, given)
        case .stepSlider:
            let options = LoomStepOption.read(style.steps), index = shownStep(e, count: options.count)
            name([options.first, options.last].compactMap { $0?.label }.joined(separator: " \u{2013} "))
            view.value = given ?? (options.indices.contains(index) ? options[index].label : nil)
        case .textField, .searchField, .tokenField:
            name(style.placeholder)
            view.value = fieldValue(e)
        case .segments:
            let groupValue = LoomSegmentAccessibility(of: e).groupValue
            view.value = groupValue.isEmpty ? nil : groupValue
        case .chart, .chartPreview, .chartLegend:
            let chart = shownChart(e)
            name(chart.label)
            view.value = given ?? chart.value
        default:
            readContent(of: e, role: role, into: &view)
        }
        return view
    }

    private func givenValue(of e: Element) -> Value { e.style.accessibilityValue.asString == "" ? .null : e.style.accessibilityValue }

    private func readContent(of e: Element, role: LoomAccessibilityRole, into view: inout LoomSpokenView) {
        let explicit = givenValue(of: e), isNamed = LoomAccessibilityRole(named: e.style.accessibilityRole) != nil
        let content = readsParts(of: e) ? LoomSpokenContent(of: e, readsSensitive: readsSensitive) { text(of: $0) } : LoomSpokenContent()
        var (label, details) = content.named(view.label)
        view.isContent = true
        while let last = details.last, last.allSatisfy(LoomSpokenContent.isChevron) { details.removeLast() }
        if !isNamed { view.state = content.state?.kind }
        if role.holdsState || view.state != nil {
            let state = explicit.spokenState(selected: role.holdsState ? e.style.accessibilitySelected : nil)
            view.isOn = state.isOn ?? content.state?.on ?? false
            view.value = state.words ?? details.joined(separator: ", ")
        } else {
            view.value = explicit == .null ? details.joined(separator: ", ") : explicit.text
        }
        label = LoomSpokenContent.trimmed(label)
        view.label = label
        view.value = view.value.map(LoomSpokenContent.trimmed).flatMap { $0.isEmpty ? nil : $0 }
        if view.help.isEmpty { view.help = content.help }
    }
}
