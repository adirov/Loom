import LoomCore
@testable import LoomUI
import XCTest

final class CodeFieldRulesTests: XCTestCase {
    private func key(_ code: UInt16, _ characters: String = "", _ modifiers: LoomModifierFlags = [], locked: Bool = false, busy: Bool = false) -> LoomCodeFieldKey {
        let event = InputEventStub(.keyDown, key: code, characters: characters, modifiers: modifiers)
        return LoomCodeFieldKey(event, locked: locked, busy: busy)
    }

    func testBothDigitRowsTypeTheSameDigits() {
        let row: [UInt16] = [29, 18, 19, 20, 21, 23, 22, 26, 28, 25], pad: [UInt16] = [82, 83, 84, 85, 86, 87, 88, 89, 91, 92]
        XCTAssertEqual(row.map { key($0) }, (0...9).map { .digit($0) })
        XCTAssertEqual(pad.map { key($0) }, (0...9).map { .digit($0) })
        XCTAssertNil(LoomKeyNames.digit(90))
        XCTAssertEqual(["5", "\u{0665}"].map { key(0, $0) }, [.digit(5), .digit(5)])
    }

    func testEditingKeysMoveDeleteAndSubmit() {
        XCTAssertEqual(key(51, "\u{7f}"), .delete)
        XCTAssertEqual(key(123), .move(right: false))
        XCTAssertEqual(key(124), .move(right: true))
        XCTAssertEqual(key(48, "\t"), .move(right: true))
        XCTAssertEqual(key(48, "\t", .shift), .move(right: false))
        XCTAssertEqual(key(36, "\r"), .submit)
        XCTAssertEqual(key(76, "\r"), .submit)
    }

    func testOtherCharactersAreRefusedAndADeadKeyIsIgnored() {
        XCTAssertEqual(key(0, "a"), .refuse)
        XCTAssertEqual(key(49, " "), .refuse)
        XCTAssertEqual(key(117, "\u{F728}"), .refuse)
        XCTAssertEqual(key(33, ""), .ignore)
    }

    func testCommandKeysPassOn() {
        XCTAssertEqual(key(9, "v", .command), .pass)
        XCTAssertEqual(key(18, "1", .control), .pass)
        XCTAssertEqual(key(18, "1", .option), .digit(1))
    }

    func testAHostMayNameItsKeys() {
        func named(_ name: String, _ modifiers: LoomModifierFlags = [], locked: Bool = false) -> LoomCodeFieldKey {
            LoomCodeFieldKey(name, modifiers: modifiers, locked: locked, busy: false)
        }
        XCTAssertEqual(["tab", "right", "left", "delete", "return", "forwardDelete", "home"].map { named($0) },
                       [.move(right: true), .move(right: true), .move(right: false), .delete, .submit, .refuse, .refuse])
        XCTAssertEqual(named("tab", .shift), .move(right: false))
        XCTAssertEqual(named("tab", .command), .pass)
        XCTAssertEqual(named("tab", .shift, locked: true), .leave(forward: false))
    }

    func testALockedFieldOnlyLetsTabLeave() {
        XCTAssertEqual(key(48, "\t", locked: true), .leave(forward: true))
        XCTAssertEqual(key(48, "\t", .shift, locked: true), .leave(forward: false))
        XCTAssertEqual(key(18, "1", locked: true), .ignore)
        XCTAssertEqual(key(9, "v", .command, locked: true), .ignore)
    }

    func testABusyFieldOnlyMoves() {
        XCTAssertEqual(key(48, "\t", busy: true), .move(right: true))
        XCTAssertEqual(key(18, "1", busy: true), .ignore)
        XCTAssertEqual(key(36, "\r", busy: true), .ignore)
    }

    func testCellsAreSpokenWithTheirPlaceAndDigit() {
        let plain = LoomCodeFieldNames { $0 }
        XCTAssertEqual(plain.cell(0, of: 5), "Digit 1 of 5")
        XCTAssertEqual(LoomCodeFieldNames { _ in nil }.cell(4, of: 5), "Digit 5 of 5")
        XCTAssertEqual(LoomCodeFieldNames { _ in "Ziffer %d von %d" }.cell(1, of: 5), "Ziffer 2 von 5")
        var entry = LoomCodeEntry()
        entry.resize(to: 3)
        XCTAssertTrue(entry.set(7, at: 1))
        XCTAssertEqual((0...3).map(entry.text), ["", "7", "", ""])
    }

    func testOnlyAFocusedUnlockedFieldOutlinesACell() {
        var entry = LoomCodeEntry()
        entry.resize(to: 3)
        entry.focused = 2
        XCTAssertEqual(entry.outlined(isFocused: true, locked: false), 2)
        XCTAssertNil(entry.outlined(isFocused: true, locked: true))
        XCTAssertNil(entry.outlined(isFocused: false, locked: false))
    }

    func testAPasteTakesTheFirstItemWithDigits() {
        XCTAssertEqual(LoomCodeEntry.pasted(["code", "验证码 12345，一分钟内有效", "999"]), [1, 2, 3, 4, 5])
        XCTAssertEqual(LoomCodeEntry.pasted(["1-2 3"]), [1, 2, 3])
        XCTAssertNil(LoomCodeEntry.pasted(["", "no digits"]))
        XCTAssertNil(LoomCodeEntry.pasted([]))
    }
}
