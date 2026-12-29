#if LOOM_PORTABLE
import CLoomBridge
import Foundation
import LoomBridge
import LoomSpelling

struct LoomQuoteMarks: Equatable {
    let open: String
    let close: String
    let innerOpen: String
    let innerClose: String

    init(open: String, close: String, innerOpen: String, innerClose: String) {
        (self.open, self.close, self.innerOpen, self.innerClose) = (open, close, innerOpen, innerClose)
    }

    init(language: String) {
        let locale = Locale(identifier: language)
        self.init(open: locale.quotationBeginDelimiter ?? "\u{201C}", close: locale.quotationEndDelimiter ?? "\u{201D}",
                  innerOpen: locale.alternateQuotationBeginDelimiter ?? "\u{2018}", innerClose: locale.alternateQuotationEndDelimiter ?? "\u{2019}")
    }
}

enum LoomTypingRules {
    typealias Kinds = LoomTextCheckingSession.SubstitutionKinds
    typealias Candidate = LoomTextCheckingSession.SubstitutionCandidate

    static func substitutions(_ kinds: Kinds, in text: NSString, range: NSRange, languages: [String] = Locale.preferredLanguages) -> [Candidate] {
        guard kinds.contains(.quote) || kinds.contains(.dash) else { return [] }
        let start = text.paragraphRange(for: NSRange(location: range.location, length: 0)).location
        let letters = Array(text.substring(with: NSRange(location: start, length: NSMaxRange(range) - start)).utf16)
        let scripts: [LoomSpellingScript?] = kinds.contains(.quote) ? [nil] + Array(Set(letters.compactMap { LoomSpellingScript($0) })) : []
        let marks = scripts.flatMap { script -> [UInt16] in
            let marks = LoomQuoteMarks(language: language(of: script, languages))
            let code = script.flatMap { LoomSpellingScript.allCases.firstIndex(of: $0) }.map { $0 + 1 } ?? 0
            return [UInt16(code)] + [marks.open, marks.close, marks.innerOpen, marks.innerClose].flatMap { [UInt16(clamping: $0.utf16.count)] + $0.utf16 }
        }
        let answer = loom_typing_substitutions(letters, letters.count, range.location - start, kinds.contains(.quote), kinds.contains(.dash), marks, marks.count)
        let rows = (try? answer.numbers())?.map { Int($0) } ?? []
        var found: [Candidate] = [], at = 0
        while at + 4 <= rows.count, at + 4 + rows[at + 3] <= rows.count {
            let end = at + 4 + rows[at + 3], replacement = rows[at + 4 ..< end].map { UInt16(truncatingIfNeeded: $0) }
            found.append(Candidate(kind: rows[at] == 0 ? .quote : .dash, range: NSRange(location: rows[at + 1] + start, length: rows[at + 2]), replacement: String(decoding: replacement, as: UTF16.self)))
            at = end
        }
        return found
    }

    static func language(of script: LoomSpellingScript?, _ languages: [String]) -> String {
        guard let script else { return languages.first ?? "en" }
        if let own = languages.first(where: { LoomSpellingScript(tag: $0) == script }) { return own }
        switch script {
        case .cyrillic: return "ru"
        case .greek: return "el"
        case .armenian: return "hy"
        case .hebrew: return "he"
        case .arabic: return "ar"
        case .georgian: return "ka"
        case .hangul: return "ko"
        case .devanagari: return "hi"
        case .bengali: return "bn"
        default: return "en"
        }
    }
}
#endif
