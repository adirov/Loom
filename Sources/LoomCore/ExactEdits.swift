import Foundation

public extension NSMutableString {
    func replaceExactly(in range: NSRange, with text: String) {
        #if canImport(Darwin)
        replaceCharacters(in: range, with: text)
        #else
        replaceWholeLetters(around: range, with: text)
        #endif
    }
}

public extension NSMutableAttributedString {
    func replaceExactly(in range: NSRange, with text: String) {
        #if canImport(Darwin)
        replaceCharacters(in: range, with: text)
        #else
        replaceWholeLetters(around: range, with: text)
        #endif
    }

    func replaceExactly(in range: NSRange, with text: NSAttributedString) {
        #if canImport(Darwin)
        replaceCharacters(in: range, with: text)
        #else
        replaceWholeLetters(around: range, with: text)
        #endif
    }
}

extension NSMutableString {
    func replaceWholeLetters(around range: NSRange, with text: String) {
        let letters = wholeLetters(around: range)
        replaceCharacters(in: letters, with: letters == range ? text : replacing(range, in: letters, with: text))
    }
}

extension NSMutableAttributedString {
    func replaceWholeLetters(around range: NSRange, with text: String) {
        guard mutableString.wholeLetters(around: range) != range else { return replaceCharacters(in: range, with: text) }
        let source = range.length > 0 ? range.location : max(0, range.location - 1)
        replaceWholeLetters(around: range, with: NSAttributedString(string: text, attributes: attributes(at: source, effectiveRange: nil)))
    }

    func replaceWholeLetters(around range: NSRange, with text: NSAttributedString) {
        let letters = mutableString.wholeLetters(around: range)
        guard letters != range else { return replaceCharacters(in: range, with: text) }
        let result = NSMutableAttributedString(string: mutableString.replacing(range, in: letters, with: text.string))
        let head = NSRange(location: letters.location, length: range.location - letters.location)
        result.copyAttributes(of: self, in: head, to: 0)
        result.copyAttributes(of: text, in: NSRange(location: 0, length: text.length), to: head.length)
        result.copyAttributes(of: self, in: NSRange(location: NSMaxRange(range), length: NSMaxRange(letters) - NSMaxRange(range)), to: head.length + text.length)
        replaceCharacters(in: letters, with: result)
    }

    private func copyAttributes(of text: NSAttributedString, in range: NSRange, to location: Int) {
        var run = NSRange(location: range.location, length: 0)
        while NSMaxRange(run) < NSMaxRange(range) {
            let fields = text.attributes(at: NSMaxRange(run), effectiveRange: &run), part = NSIntersectionRange(run, range)
            setAttributes(fields, range: NSRange(location: location + part.location - range.location, length: part.length))
        }
    }
}

private extension NSString {
    func wholeLetters(around range: NSRange) -> NSRange {
        func letter(at index: Int) -> NSRange { index < length ? rangeOfComposedCharacterSequence(at: index) : NSRange(location: index, length: 0) }
        var start = range.location, end = NSMaxRange(range)
        while letter(at: start).location < start { start = letter(at: start).location }
        while letter(at: end).location < end { end = NSMaxRange(letter(at: end)) }
        return NSRange(location: start, length: end - start)
    }

    func replacing(_ range: NSRange, in letters: NSRange, with text: String) -> String {
        let head = (letters.location..<range.location).map(character(at:)), tail = (NSMaxRange(range)..<NSMaxRange(letters)).map(character(at:))
        return String(decoding: head + Array(text.utf16) + tail, as: UTF16.self)
    }
}
