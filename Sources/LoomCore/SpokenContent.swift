import CLoomBridge
import Foundation

extension Value {
    func spokenState(selected: Bool?) -> (isOn: Bool?, words: String?) {
        if let selected { return (selected, asString) }
        switch self {
        case .null: return (nil, nil)
        case .string("0"), .string("1"): return (self == .string("1"), nil)
        default: return (isTruthy, asString)
        }
    }
}

public struct LoomSpokenContent {
    public private(set) var parts: [String] = [], help = "", state: (kind: LoomAccessibilityRole, on: Bool)?

    public init() {}

    public init(of e: Element, readsSensitive: @autoclosure () -> Bool, text: (Element) -> String) {
        gather(e, readsSensitive, text)
    }

    private mutating func gather(_ e: Element, _ readsSensitive: () -> Bool, _ text: (Element) -> String) {
        for child in e.children where !child.style.hidden && LoomFocusTraversal.speaksChild(child, in: e) {
            let s = child.style
            if LoomAccessibilityRole.isWithheld(s.accessibilityRole, readsSensitive: readsSensitive()) { continue }
            if state == nil {
                if let kind = LoomAccessibilityRole(named: s.accessibilityRole), kind.holdsState {
                    state = (kind, s.accessibilityValue.spokenState(selected: s.accessibilitySelected).isOn ?? (!s.checkmark.isEmpty && s.value != 0))
                } else if child.kind == .toggle || (child.kind == .image && !s.checkmark.isEmpty) {
                    state = (child.kind == .toggle ? .toggle : .checkBox, s.value != 0)
                }
            }
            if help.isEmpty { help = s.accessibilityHelp }
            if !s.accessibilityLabel.isEmpty {
                parts.append(s.accessibilityLabel)
            } else if child.kind == .text {
                let words = text(child)
                if !words.isEmpty { parts.append(words) }
            } else {
                gather(child, readsSensitive, text)
            }
        }
    }

    public func named(_ label: String) -> (label: String, details: [String]) {
        label.isEmpty ? (parts.first ?? "", Array(parts.dropFirst())) : (label, [])
    }

    public static func isChevron(_ character: Character) -> Bool {
        if loomRustControls { return character.unicodeScalars.count == 1 && loom_access_chevron(character.unicodeScalars.first?.value ?? 0) }
        return character == ">" || character == "›" || character == "→" || character == "❯"
    }

    public static func trimmed(_ text: String) -> String {
        if loomRustControls { return LoomAccessibilityRole.trimmed(text, chevrons: true) }
        var result = text.trimmingCharacters(in: .whitespacesAndNewlines)
        while let last = result.last, isChevron(last), result.count > 1 {
            result.removeLast()
            result = result.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        return result
    }
}
