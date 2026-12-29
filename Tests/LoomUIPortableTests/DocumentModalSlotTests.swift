import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class DocumentModalSlotTests: XCTestCase {
    func testFramesAndMediaSlots() {
        let container = CGRect(x: 20, y: 30, width: 100, height: 100)
        let content = container.insetBy(dx: 5, dy: 10)
        let clip = LoomDocumentModal.relativeFrame(content, container: container, missing: .zero)
        XCTAssertEqual(clip, CGRect(x: 5, y: 10, width: 90, height: 80))
        XCTAssertEqual(LoomDocumentModal.relativeFrame(nil, container: container, missing: clip), clip)
        XCTAssertEqual(LoomDocumentModal.MediaSlot("modal:content2"), .content)
        XCTAssertEqual(LoomDocumentModal.MediaSlot("modal:footerView"), .footer)
        XCTAssertNil(LoomDocumentModal.MediaSlot("modal:footerView2"))
    }

    func testBatchOnlyReportsChanges() throws {
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("state hit = 0\nRect().onTap { hit = 1 }"), trust: .untrusted))
        XCTAssertTrue(LoomDocumentModal.apply(["hit": .int(2)], to: runtime))
        XCTAssertFalse(LoomDocumentModal.apply(["hit": .int(2)], to: runtime))
    }
}
