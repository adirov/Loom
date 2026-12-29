import Foundation
import LoomCore
import XCTest

final class SearchFieldModelTests: XCTestCase {
    func testFramesTrackMutationsAndBackingScale() {
        var layout = LoomSearchFieldLayout(size: CGSize(width: 300, height: 30), placeholderSize: CGSize(width: 45, height: 15),
                                           searchImageSize: CGSize(width: 12, height: 12), clearSize: CGSize(width: 13, height: 13))
        let original = layout
        layout.alignsLeft = true
        layout.tokensWidth = 40
        layout.placeholderSize.width += 10
        layout.searchImageSize.height = 16
        layout.clearSize.width = 15
        XCTAssertEqual(layout.holderFrame, CGRect(x: 10, y: 5, width: 120, height: 21))
        XCTAssertEqual(layout.iconFrame, CGRect(x: 4, y: 2, width: 12, height: 16))
        XCTAssertEqual(layout.inputFrame, CGRect(x: 73, y: 7, width: 235, height: 21))
        XCTAssertEqual(layout.clearFrame(scale: 2).minY, 8.5)
        XCTAssertEqual(layout.clearFrame(scale: 1).minY, 9)
        layout.bareInsets = .init(left: 30, right: 24)
        layout.bareInsets?.left = 28
        layout.size.width = 200
        XCTAssertEqual(layout.inputFrame, CGRect(x: 26, y: 7, width: 150, height: 21))
        XCTAssertEqual(original.inputFrame, CGRect(x: 138, y: 7, width: 239, height: 21))
        let point = CGPoint(x: 199, y: 15), field = LoomSearchFieldModel(state: .focus, hasText: true, isBare: true)
        XCTAssertTrue(field.pressesClear(at: point, in: layout, scale: 2))
        XCTAssertEqual(field.release(at: point, pressedClear: true, isResponder: false, in: layout, scale: 2), .cancel)
    }

    func testQueriesKeepUnicodeBoundariesAndCanonicalEquality() {
        let query = "猫👩🏿‍💻עברית"
        XCTAssertEqual(LoomSearchFieldSnapshot.reported(state: .focus, text: "\u{a0}\(query)\u{2028}", responder: true).query, query)
        XCTAssertEqual(LoomSearchFieldText.singleLine("\r\n \(query) \n"), " \(query) ")
        XCTAssertEqual(LoomSearchFieldSnapshot.reported(state: .none, text: query, responder: false).query, "")
        let start = NSRange(location: 0, length: 0)
        XCTAssertTrue(LoomSearchFieldReplacement(nil, range: start, fieldIsEmpty: true).isAccepted)
        XCTAssertFalse(LoomSearchFieldReplacement("", range: start, fieldIsEmpty: true).isAccepted)
        XCTAssertFalse(LoomSearchFieldReplacement("\u{85}\r\n", range: start, fieldIsEmpty: false).isAccepted)
        var binding = LoomSearchFieldBinding()
        XCTAssertFalse(binding.received("é", fieldText: " e\u{301} ", state: .focus, isResponder: false).replaces)
        XCTAssertTrue(binding.received("", fieldText: "é", state: .focus, isResponder: false).closes)
    }

    func testOnlyAnExtendingMoveRequestsANeighborOfANonemptySelection() {
        let selection = NSRange(location: 2, length: 4)
        let collapsed = LoomSearchFieldCaretMove(from: selection, anchor: 6, forward: false, extending: false) { _ in
            XCTFail("collapsing uses the existing edge")
            return nil
        }
        XCTAssertEqual(collapsed.selection, NSRange(location: 2, length: 0))
        var seen: [Int] = []
        let extended = LoomSearchFieldCaretMove(from: selection, anchor: 6, forward: false, extending: true) { seen.append($0); return 0 }
        XCTAssertEqual(seen, [2])
        XCTAssertEqual(extended.selection, NSRange(location: 0, length: 6))
        XCTAssertEqual(extended.anchor, 6)
        XCTAssertEqual(extended.head, 0)
    }
}
