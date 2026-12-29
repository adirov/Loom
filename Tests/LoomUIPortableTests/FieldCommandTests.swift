@testable import LoomCore
import XCTest

final class FieldCommandTests: XCTestCase {
    func testCommandsOfAFieldAreReadByName() {
        XCTAssertEqual(LoomFieldCommand("cancelOperation:"), .cancel)
        XCTAssertEqual(LoomFieldCommand("deleteBackward:"), .deleteBackward)
        XCTAssertEqual(LoomFieldCommand("insertNewline:"), .submit)
        for name in ["insertLineBreak:", "moveUp:", "insertNewline", ""] { XCTAssertNil(LoomFieldCommand(name), name) }
    }

    func testMovementCommandsHaveKeyNames() {
        let names = ["moveUp:": "up", "moveDown:": "down", "insertTab:": "tab", "insertBacktab:": "tab", "scrollPageUp:": "pageUp", "pageUp:": "pageUp",
                     "scrollPageDown:": "pageDown", "pageDown:": "pageDown", "cancelOperation:": "escape"]
        for (command, key) in names { XCTAssertEqual(LoomFieldCommand.keyName(command), key, command) }
        for name in ["insertNewline:", "deleteBackward:", "moveLeft:", "moveUp", "moveUp:\0extra", "", "moveUp:" + String(repeating: "a", count: 65536)] { XCTAssertNil(LoomFieldCommand.keyName(name), name) }
    }
}
