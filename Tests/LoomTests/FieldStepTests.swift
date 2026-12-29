@testable import LoomCore
import XCTest

final class FieldStepTests: XCTestCase {
    func testReturnSubmitsAndBackspaceRemovesOnlyAnEmptyField() {
        let field = Element(node: 0, kind: .textField)
        var reads = 0
        func step(_ command: LoomFieldCommand?, empty: Bool = true) -> LoomFieldStep {
            func isEmpty() -> Bool {
                reads += 1
                return empty
            }
            return LoomFieldStep(command, in: field, empty: isEmpty())
        }
        XCTAssertEqual(step(nil), .pass)
        XCTAssertEqual(step(.cancel), .pass)
        XCTAssertEqual(step(.submit), .handled)
        XCTAssertEqual(step(.deleteBackward), .pass)
        field.storedStyle.onTap = 7
        field.storedStyle.onRemove = 8
        XCTAssertEqual(step(.submit), .submit(7))
        XCTAssertEqual(step(.cancel), .pass)
        XCTAssertEqual(reads, 0)
        XCTAssertEqual(step(.deleteBackward, empty: false), .pass)
        XCTAssertEqual(step(.deleteBackward), .remove(8))
        XCTAssertEqual(reads, 2)
        field.storedStyle.secretField = "password"
        XCTAssertEqual(step(.submit), .submitSecret)
    }

    func testALineBreakIsAddedOnlyToATallFieldThatIsNotSecure() {
        let field = Element(node: 0, kind: .textField)
        func step() -> LoomFieldStep { LoomFieldStep(.submit, in: field, breaksLine: true, empty: false) }
        XCTAssertFalse(LoomFieldStep.takesLines(field))
        XCTAssertEqual(step(), .handled)
        field.storedStyle.lineLimit = 1
        XCTAssertFalse(LoomFieldStep.takesLines(field))
        field.storedStyle.lineLimit = 2
        XCTAssertTrue(LoomFieldStep.takesLines(field))
        XCTAssertEqual(step(), .newline)
        XCTAssertEqual(LoomFieldStep(.submit, in: field, empty: false), .handled)
        field.storedStyle.secure = true
        XCTAssertFalse(LoomFieldStep.takesLines(field))
        XCTAssertEqual(step(), .handled)
        let search = Element(node: 0, kind: .searchField)
        search.storedStyle.lineLimit = 2
        XCTAssertFalse(LoomFieldStep.takesLines(search))
    }
}
