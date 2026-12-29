import CLoomBridge
import Foundation

enum TextCheckingToggle: String, CaseIterable {
    case spelling = "toggleContinuousSpellChecking:"
    case grammar = "toggleGrammarChecking:"
    case correction = "toggleAutomaticSpellingCorrection:"
    case quotes = "toggleAutomaticQuoteSubstitution:"
    case dashes = "toggleAutomaticDashSubstitution:"
    case replacement = "toggleAutomaticTextReplacement:"
    case smartInsertDelete = "toggleSmartInsertDelete:"
    case links = "toggleAutomaticLinkDetection:"
    case dataDetectors = "toggleAutomaticDataDetection:"
}

enum TextCheckingCommand: Equatable {
    case toggle(TextCheckingToggle)
    case check, showPanel, ignore, learn, change

    init?(_ name: String) {
        switch name {
        case "checkSpelling:": self = .check
        case "showGuessPanel:": self = .showPanel
        case "ignoreSpelling:": self = .ignore
        case "learnSpelling:": self = .learn
        case "changeSpelling:": self = .change
        default:
            guard let toggle = TextCheckingToggle(rawValue: name) else { return nil }
            self = .toggle(toggle)
        }
    }

    func isAllowed(isEditable: Bool, textLength: Int) -> Bool {
        switch self {
        case .toggle: return true
        case .check, .showPanel: return textLength > 0
        case .ignore, .learn, .change: return isEditable
        }
    }
}

extension TextEditorSpellingChoice {
    func applies(to text: NSString) -> Bool {
        range.location >= 0 && NSMaxRange(range) <= text.length && text.substring(with: range) == word
    }
}

extension LoomTextCheckingSession.Mark {
    init?(state: Int) { self.init(rawValue: loom_checking_mark(state)) }
}

extension LoomTextCheckingSession {
    static func misspelling(at index: Int, length: Int, marked: (Int) -> (state: Int, range: NSRange)?) -> NSRange? {
        for candidate in [index, index - 1] where candidate >= 0 && candidate < length {
            if let run = marked(candidate), Mark(state: run.state) == .spelling { return run.range }
        }
        return nil
    }

    static func typedRange(in text: NSString, caret: Int) -> NSRange? {
        let paragraph = text.paragraphRange(for: NSRange(location: max(0, caret - 1), length: 0))
        return caret > paragraph.location ? NSRange(location: paragraph.location, length: caret - paragraph.location) : nil
    }
}
