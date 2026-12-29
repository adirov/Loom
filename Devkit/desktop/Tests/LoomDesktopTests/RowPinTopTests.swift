import Foundation
@testable import LoomCore
import XCTest

final class RowPinTopTests: XCTestCase {
    func testAPinTopSkipsTransparentParents() {
        let root = Element(node: 0, kind: .zstack)
        root.frame = CGRect(x: 0, y: 10, width: 200, height: 300)
        let stack = Element(node: 1, kind: .vstack)
        stack.frame = CGRect(x: 0, y: 20, width: 200, height: 300)
        stack.parent = root
        let group = Element(node: 2, kind: .group)
        group.frame = CGRect(x: 0, y: 40, width: 200, height: 300)
        group.parent = stack
        let conditional = Element(node: 3, kind: .conditional)
        conditional.frame = CGRect(x: 0, y: 50, width: 200, height: 300)
        conditional.parent = group
        let pin = Element(node: 4, kind: .rect)
        pin.frame = CGRect(x: 0, y: 5, width: 30, height: 20)
        pin.parent = conditional
        XCTAssertEqual(pin.rowPinTop, 30)
    }
}
