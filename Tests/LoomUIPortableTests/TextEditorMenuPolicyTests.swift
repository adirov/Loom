import Foundation
@testable import LoomUI
import XCTest

final class TextEditorMenuPolicyTests: XCTestCase {
    func testAllowsCommandMatrix() {
        XCTAssertEqual(TextEditorMenuPolicy.allowsCommand("uppercaseWord:", isEditable: true, textLength: 5, isSpeaking: false), true)
        XCTAssertEqual(TextEditorMenuPolicy.allowsCommand("uppercaseWord:", isEditable: false, textLength: 5, isSpeaking: false), false)
        XCTAssertEqual(TextEditorMenuPolicy.allowsCommand("replaceQuotesInSelection:", isEditable: true, textLength: 0, isSpeaking: false), false)
        XCTAssertEqual(TextEditorMenuPolicy.allowsCommand("startSpeaking:", isEditable: false, textLength: 1, isSpeaking: false), true)
        XCTAssertEqual(TextEditorMenuPolicy.allowsCommand("startSpeaking:", isEditable: true, textLength: 0, isSpeaking: false), false)
        XCTAssertEqual(TextEditorMenuPolicy.allowsCommand("stopSpeaking:", isEditable: false, textLength: 0, isSpeaking: true), true)
        XCTAssertEqual(TextEditorMenuPolicy.allowsCommand("stopSpeaking:", isEditable: false, textLength: 10, isSpeaking: false), false)
        XCTAssertEqual(TextEditorMenuPolicy.allowsCommand("lookUpInDictionary:", isEditable: false, textLength: 0, isSpeaking: false), true)
        XCTAssertEqual(TextEditorMenuPolicy.allowsCommand("orderFrontSubstitutionsPanel:", isEditable: false, textLength: 0, isSpeaking: false), true)
        XCTAssertNil(TextEditorMenuPolicy.allowsCommand("copy:", isEditable: true, textLength: 5, isSpeaking: false))
    }

    func testCappedGuessesAndLookUpValidation() {
        XCTAssertEqual(TextEditorMenuPolicy.cappedGuesses(Array(1...12)), Array(1...8))
        XCTAssertTrue(TextEditorMenuPolicy.isValidLookUpWord("Swift6"))
        XCTAssertTrue(TextEditorMenuPolicy.isValidLookUpWord("hello!"))
        XCTAssertFalse(TextEditorMenuPolicy.isValidLookUpWord("...---"))
        XCTAssertFalse(TextEditorMenuPolicy.isValidLookUpWord(""))
    }

    func testMappedRunRangeHandlesGrowthAndClamping() {
        XCTAssertEqual(TextEditorMenuPolicy.mappedRunRange(start: 3, prefixTransformedUTF16Count: 7), NSRange(location: 3, length: 4))
        XCTAssertEqual(TextEditorMenuPolicy.mappedRunRange(start: 5, prefixTransformedUTF16Count: 2), NSRange(location: 5, length: 0))
    }

    func testSortedReplacementIndicesFiltersToScopeDescending() {
        let ranges = [
            NSRange(location: 0, length: 3),
            NSRange(location: 2, length: 2),
            NSRange(location: 5, length: 3),
            NSRange(location: 9, length: 4),
            NSRange(location: 10, length: 2)
        ]
        XCTAssertEqual(TextEditorMenuPolicy.sortedReplacementIndices(ranges: ranges, inside: NSRange(location: 2, length: 8)), [2, 1])
    }

    func testReplacementOrderWithNoMatchesAndTiedStarts() {
        let scope = NSRange(location: 2, length: 4)
        XCTAssertEqual(TextEditorMenuPolicy.sortedReplacementIndices(ranges: [], inside: scope), [])
        let outside = NSRange(location: 0, length: 1)
        XCTAssertEqual(TextEditorMenuPolicy.sortedReplacementIndices(ranges: [outside], inside: scope), [])
        let ranges = [outside, NSRange(location: 3, length: 2), NSRange(location: 3, length: 1)]
        XCTAssertEqual(TextEditorMenuPolicy.sortedReplacementIndices(ranges: ranges, inside: scope), [1, 2])
    }

    func testAdjustedSelectionUpdatesCaretAndExpandedRanges() {
        let expanded = TextEditorMenuPolicy.adjustedSelection(
            initial: NSRange(location: 2, length: 8),
            scope: NSRange(location: 2, length: 8),
            applied: [
                .init(range: NSRange(location: 6, length: 2), replacementLength: 5),
                .init(range: NSRange(location: 2, length: 1), replacementLength: 0)
            ]
        )
        XCTAssertEqual(expanded, .init(range: NSRange(location: 2, length: 10), updatesTypingAttributes: false))

        let caretShifted = TextEditorMenuPolicy.adjustedSelection(
            initial: NSRange(location: 10, length: 0),
            scope: NSRange(location: 0, length: 20),
            applied: [
                .init(range: NSRange(location: 12, length: 1), replacementLength: 4),
                .init(range: NSRange(location: 8, length: 4), replacementLength: 1),
                .init(range: NSRange(location: 2, length: 2), replacementLength: 5)
            ]
        )
        XCTAssertEqual(caretShifted, .init(range: NSRange(location: 12, length: 0), updatesTypingAttributes: true))

        let dashReplacement = TextEditorMenuPolicy.adjustedSelection(
            initial: NSRange(location: 10, length: 0),
            scope: NSRange(location: 0, length: 10),
            applied: [.init(range: NSRange(location: 6, length: 2), replacementLength: 1)]
        )
        XCTAssertEqual(dashReplacement, .init(range: NSRange(location: 9, length: 0), updatesTypingAttributes: true))
    }
}
