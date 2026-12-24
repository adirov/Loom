import Foundation
import LoomCore

extension LoomShapedLine {
    func addAttributes(in range: NSRange, to text: NSMutableAttributedString) {
        for part in styledParts {
            let shared = NSIntersectionRange(part.range, range)
            guard shared.length > 0 else { continue }
            let target = NSRange(location: shared.location - range.location, length: shared.length)
            if let font = part.font { text.addAttribute(.font, value: font, range: target) }
            if let strike = part.strike { text.addAttribute(.strikethroughStyle, value: strike, range: target) }
            if part.underline { text.addAttribute(.underlineStyle, value: 1, range: target) }
        }
    }

    #if canImport(CoreText)
    private var styledParts: [(range: NSRange, font: LoomFont?, strike: Any?, underline: Bool)] {
        glyphRuns.map { run in
            let attributes = run.attributes
            let strike = attributes[LoomCoreTextBackend.legacyStrikeKey.rawValue as NSString] != nil ? 1 : attributes[NSAttributedString.Key.strikethroughStyle.rawValue as NSString]
            return (run.characterRange, run.font, strike, attributes[LoomCoreTextBackend.underlineKey.rawValue as NSString] != nil)
        }
    }
    #else
    private var styledParts: [(range: NSRange, font: LoomFont?, strike: Any?, underline: Bool)] {
        glyphs.filter { !$0.isToken }.map { ($0.range, $0.style.font, $0.style.strikethrough ? 1 : nil, $0.style.underline) }
    }
    #endif
}
