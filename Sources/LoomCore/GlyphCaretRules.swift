import CLoomBridge
import Foundation

package enum LoomGlyphCaretRules {
    static func isPlain(_ unit: UInt16) -> Bool {
        loom_glyph_plain(unit)
    }

    package static func keepsGlyphs(recoloredAt borders: [Int], in text: String) -> Bool {
        for b in borders where b <= 0 { return false }
        if #available(macOS 26, *) {
            let bytes = text.utf8.span
            let n = bytes.count
            var ascii = true
            var i = 0
            while i < n {
                let b = bytes[i]
                if b < 0x20 || b > 0x7E {
                    ascii = false
                    break
                }
                i += 1
            }
            if ascii {
                for b in borders where b >= n { return false }
                return true
            }
        }
        let length = text.utf8.count
        return text.withCString { loom_glyph_reuse($0, length, borders, borders.count) }
    }

    static func startsVisibleCharacter(in text: NSString, at index: Int) -> Bool {
        let unit = text.character(at: index)
        guard Unicode.Scalar(unit).map({ !CharacterSet.controlCharacters.contains($0) }) ?? (0xD83C...0xD83E).contains(unit) else { return false }
        return text.rangeOfComposedCharacterSequence(at: index).location == index
    }

    static func isPlainEdge(in text: NSString, at index: Int, start: Int, end: Int) -> Bool {
        isPlain(text.character(at: index))
            && (index == start || isPlain(text.character(at: index - 1)))
            && (index + 1 == end || isPlain(text.character(at: index + 1)) || startsVisibleCharacter(in: text, at: index + 1))
    }

    static func isCharacter(in text: NSString, from start: Int, to end: Int, startsRun: Bool) -> Bool {
        if end == start + 1, !startsRun || (isPlain(text.character(at: start)) && (start == 0 || isPlain(text.character(at: start - 1)))) { return true }
        let character = text.rangeOfComposedCharacterSequence(at: start)
        return character.location == start && (end == start + 1 || end == NSMaxRange(character))
    }

    static func endsWithSpaceAfterWord(in text: NSString, start: Int, end: Int) -> Bool {
        end - start > 1 && text.character(at: end - 1) == 0x20 && text.character(at: end - 2) != 0x20 && isPlain(text.character(at: end - 2))
            && (end == text.length || isPlain(text.character(at: end)) || startsVisibleCharacter(in: text, at: end))
    }

    static func kernedCaretOffset(
        previousPen: CGFloat,
        previousAdvance: CGFloat,
        beforeAdvance: CGFloat,
        beforeKern: CGFloat,
        glyphPen: CGFloat,
        glyphAdvance: CGFloat,
        afterAdvance: CGFloat?,
        afterKern: CGFloat?,
        centersInKerning: Bool
    ) -> CGFloat? {
        if beforeKern == 0 {
            return beforeAdvance == previousAdvance ? glyphPen : nil
        }
        guard beforeAdvance + beforeKern == previousAdvance,
              previousAdvance - beforeKern == beforeAdvance,
              glyphAdvance > 0,
              let afterAdvance,
              let afterKern,
              afterAdvance > 0,
              afterAdvance + afterKern == glyphAdvance,
              centersInKerning else { return nil }
        return (previousPen + beforeAdvance + glyphPen) / 2
    }
}
