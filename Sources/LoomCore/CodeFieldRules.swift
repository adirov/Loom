public enum LoomCodeFieldKey: Equatable {
    case digit(Int), delete, move(right: Bool), submit, leave(forward: Bool), refuse, ignore, pass

    public init(_ event: LoomInputEvent, locked: Bool, busy: Bool) {
        self.init(event.keyCode == 48 ? "tab" : LoomKeyNames.navigation(event.keyCode), digit: LoomKeyNames.digit(event.keyCode) ?? event.characters.flatMap { LoomCodeEntry.digits(in: $0).first }, isTyped: event.characters?.isEmpty == false,
                  modifiers: event.eventModifiers, locked: locked, busy: busy)
    }

    public init(_ name: String?, digit: Int? = nil, isTyped: Bool = true, modifiers: LoomModifierFlags, locked: Bool, busy: Bool) {
        let isTab = name == "tab", shift = modifiers.contains(.shift)
        if locked {
            self = isTab ? .leave(forward: !shift) : .ignore
        } else if busy, !isTab {
            self = .ignore
        } else if !modifiers.isDisjoint(with: [.command, .control]) {
            self = .pass
        } else if let digit {
            self = .digit(digit)
        } else if isTab {
            self = .move(right: !shift)
        } else {
            switch name {
            case "delete": self = .delete
            case "right": self = .move(right: true)
            case "left": self = .move(right: false)
            case "return": self = .submit
            default: self = isTyped ? .refuse : .ignore
            }
        }
    }
}

public struct LoomCodeFieldNames {
    let digit: String

    public init(localized: (String) -> String?) { digit = LoomAppText("VoiceOver.Common.DigitOf", "Digit %d of %d").text(localized) }

    public func cell(_ index: Int, of count: Int) -> String { LoomText.fill(digit, [String(index + 1), String(count)]) ?? digit }
}

extension LoomCodeEntry {
    public func text(at index: Int) -> String {
        guard digits.indices.contains(index), let digit = digits[index] else { return "" }
        return "\(digit)"
    }

    public func outlined(isFocused: Bool, locked: Bool) -> Int? { isFocused && !locked ? focused : nil }

    public static func pasted(_ texts: [String]) -> [Int]? { texts.lazy.map(digits(in:)).first { !$0.isEmpty } }
}
