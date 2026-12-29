import Foundation

extension LoomRustSession {
    @discardableResult
    public func write(_ value: Value, to element: Element, storing stored: Value? = nil, directInput: Bool = false) -> Bool {
        if element.style.binding != nil {
            writeBinding(element, stored ?? value, newValue: value)
        } else if let action = element.style.onChange {
            perform(action: action, on: element, arguments: [value], directInput: directInput)
        } else {
            return false
        }
        return true
    }

    public func reportScrub(_ phase: LoomSeekBar.Phase, _ value: Double? = nil, of element: Element, to action: Int32? = nil) {
        guard let action = action ?? (element.style.disabled ? nil : element.style.onScrub) else { return }
        perform(action: action, on: element, arguments: [.string(phase.rawValue), value.map { .double($0) } ?? .null])
    }

    public func report(_ hover: LoomScrubState.HoverEvent) { reportScrub(.hover, hover.value, of: hover.element, to: hover.action) }

    public func reportPage(of pager: Element, position: CGFloat, animated: Bool) {
        guard let action = pager.style.onPage else { return }
        perform(action: action, on: pager, arguments: [.double(Double(position)), .bool(animated)])
    }
}
