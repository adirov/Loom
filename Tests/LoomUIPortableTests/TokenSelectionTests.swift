import LoomCore
@testable import LoomUI
import XCTest

final class TokenSelectionTests: XCTestCase {
    private func tokens(_ ids: Int64...) -> [LoomInputToken] { ids.map { LoomInputToken(id: $0, title: "T\($0)") } }

    func testAListChangeSeparatesRemovedAddedAndRearrangedTokens() {
        XCTAssertEqual(LoomTokenChange(from: tokens(1, 2, 3), to: tokens(3, 4)).removed, tokens(1, 2))
        XCTAssertEqual(LoomTokenChange(from: tokens(3), to: tokens(3, 4)).added, tokens(4))
        XCTAssertFalse(LoomTokenChange(from: tokens(3), to: tokens(3, 4)).rearranged)
        XCTAssertTrue(LoomTokenChange(from: tokens(1, 2), to: tokens(1, 3, 2)).rearranged)
        XCTAssertTrue(LoomTokenChange(from: tokens(1, 2), to: tokens(2, 1)).rearranged)
        XCTAssertTrue(LoomTokenChange(from: tokens(1), to: [LoomInputToken(id: 1, title: "New")]).rearranged)
        XCTAssertFalse(LoomTokenChange(from: tokens(1, 2), to: tokens(1, 2)).rearranged)
        XCTAssertFalse(LoomTokenChange(from: tokens(1, 2), to: tokens(2)).rearranged)
        XCTAssertFalse(LoomTokenChange(from: tokens(2, 2), to: [LoomInputToken(id: 2, title: "A"), LoomInputToken(id: 2, title: "B")]).rearranged)
        XCTAssertFalse(LoomTokenChange(from: [], to: tokens(2, 2)).rearranged)
    }

    func testTheBridgePreservesSignedIDsAndSwiftTitleEquality() {
        let diff = LoomTokenChange(from: tokens(.min, -1, -1), to: tokens(.min, .max, .max))
        XCTAssertEqual(diff.removed, tokens(-1, -1))
        XCTAssertEqual(diff.added, tokens(.max, .max))
        XCTAssertFalse(diff.rearranged)
        let token = LoomInputToken(id: -1, title: "é")
        XCTAssertFalse(LoomTokenChange(from: [token], to: [.init(id: -1, title: "e\u{301}")]).rearranged)
        XCTAssertEqual(LoomTokenChange(from: [], to: [token]).added, [token])
        XCTAssertEqual(LoomTokenChange(from: [token], to: []).removed, [token])
    }

    func testTokensComeFromRecordsAndPlainValues() {
        let list = LoomInputToken.list(.list([.record(["id": .int(7), "title": .string("Ann")]), .record(["name": .string("Bob")]), .string("Cid")]))
        XCTAssertEqual(list, [LoomInputToken(id: 7, title: "Ann"), LoomInputToken(id: 1, title: "Bob"), LoomInputToken(id: 2, title: "Cid")])
        XCTAssertEqual(LoomInputToken.list(.null), [])
        let shared = LoomTokenFlow.read(.list([.record(["id": .int(7), "title": .string("Ann\nMarie")]), .record(["id": .int(7), "name": .string("Bob")]), .string("Cid"), .record([:])]))
        XCTAssertEqual(shared.map(\.id), [7, 7, 2, 3]); XCTAssertEqual(shared.map(\.title), ["Ann\nMarie", "Bob", "Cid", ""])
    }

    func testTheFieldReportsEachChangeOnce() {
        var state = LoomTokenFieldState()
        XCTAssertTrue(state.typed("a"))
        XCTAssertFalse(state.typed("a"))
        let list = Value.list([.record(["id": .int(1), "title": .string("T1")]), .record(["id": .int(2), "title": .string("T2")])])
        XCTAssertEqual(state.update(tokens: list), tokens(1, 2))
        XCTAssertNil(state.update(tokens: list))
        XCTAssertEqual(state.removed(leaving: tokens(2)), tokens(1))
        XCTAssertEqual(state.removed(leaving: tokens(2)), [])
        XCTAssertEqual(state.update(tokens: list), tokens(1, 2))
        XCTAssertNil(state.update(failed: .null))
        XCTAssertEqual(state.update(failed: .list([.int(2), .string("x")])), [2])
        XCTAssertNil(state.update(failed: .list([.int(2)])))
        XCTAssertEqual(state.update(failed: .list([])), [])
    }

    func testTheBoundTextWinsAndAQueryClearedByATokenIsReported() {
        var state = LoomTokenFieldState()
        XCTAssertEqual(state.update(text: "ann", shown: ""), .show)
        XCTAssertEqual(state.update(text: "ann", shown: "ann"), .none)
        XCTAssertEqual(state.update(text: "ann", shown: ""), .report)
        XCTAssertTrue(state.typed(""))
        XCTAssertEqual(state.update(text: "", shown: ""), .none)
        XCTAssertEqual(state.update(text: "bob", shown: "bob"), .none)
    }
}
