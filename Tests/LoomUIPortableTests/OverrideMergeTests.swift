import XCTest
@testable import LoomUI

final class OverrideMergeTests: XCTestCase {
    func testUnifiedDiffAndReverseRoundTrip() throws {
        let old = "a\nb\nc\nd\n"
        let new = "a\nB\nc\nd\ne\n"
        let diff = try XCTUnwrap(LoomTextMerge.unifiedDiff(from: old, to: new, name: "screen.loom"))
        XCTAssertEqual(LoomTextMerge.reverse(diff, appliedTo: new), old)
    }

    func testThreeWayMergeCombinesDisjointEditsAndReportsConflict() {
        let base = "1\n2\n3\n4\n5\n"
        let ours = "one\n2\n3\n4\n5\n"
        let theirs = "1\n2\n3\n4\nfive\n"
        XCTAssertEqual(LoomTextMerge.merge(base: base, ours: ours, theirs: theirs), .merged("one\n2\n3\n4\nfive\n"))

        let conflict = LoomTextMerge.merge(base: base, ours: "1\nX\n3\n4\n5\n", theirs: "1\nY\n3\n4\n5\n")
        if case .conflict = conflict {
        } else {
            XCTFail("expected conflict, got \(conflict)")
        }
    }

    func testLinesKeepEveryByteBetweenLineFeeds() {
        let lines: [(String, [String])] = [
            ("", [""]), ("\n", ["", ""]), ("a", ["a"]), ("a\n", ["a", ""]), ("a\n\nb", ["a", "", "b"]), ("a\r\nb\r", ["a\r", "b\r"]),
            ("\r\n\r\n", ["\r", "\r", ""]), ("a\n\u{301}b", ["a", "\u{301}b"]), ("\u{e9}\ne\u{301}", ["\u{e9}", "e\u{301}"]),
            ("a\u{2028}b\u{85}c\nd", ["a\u{2028}b\u{85}c", "d"]), ("\0\n\0", ["\0", "\0"]), ("👩\n\u{200d}👧\n🇷🇺", ["👩", "\u{200d}👧", "🇷🇺"]),
        ]
        for (text, expected) in lines {
            XCTAssertEqual(LoomTextMerge.lines(text).map { Array($0.utf8) }, expected.map { Array($0.utf8) }, text.debugDescription)
        }
    }

    func testDiffReverseAndMergeKeepLineEndingsAndMarks() throws {
        let base = "один\r\ne\u{301}\nthree\n\u{301}four\n🇷🇺"
        let ours = base.replacingOccurrences(of: "three", with: "drei"), theirs = "zero\n" + base
        let diff = try XCTUnwrap(LoomTextMerge.unifiedDiff(from: base, to: ours, name: "a.loom"))
        XCTAssertEqual(diff, "--- a/a.loom\n+++ b/a.loom\n@@ -1,5 +1,5 @@\n один\r\n e\u{301}\n-three\n+drei\n \u{301}four\n 🇷🇺\n")
        XCTAssertEqual(LoomTextMerge.reverse(diff, appliedTo: ours).map { Array($0.utf8) }, Array(base.utf8))
        XCTAssertEqual(LoomTextMerge.merge(base: base, ours: ours, theirs: theirs), .merged("zero\n" + ours))
    }
}
