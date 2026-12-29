import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class ModalContainerBindingTests: XCTestCase {
    func testReplacesByIdentityAndSkipsLookupDuringMorph() throws {
        let document = try LoomCompiler.compile(#"Rect().id("modal.container")"#)
        let first = try XCTUnwrap(LoomTestPage(document: document).root)
        let second = try XCTUnwrap(LoomTestPage(document: document).root)
        var binding = ModalContainerBinding()
        guard case .unchanged = binding.update(nil, isMorphing: false) else { return XCTFail() }
        XCTAssertFalse(binding.isPresented)
        guard case let .attach(original) = binding.update(first, isMorphing: false) else { return XCTFail() }
        XCTAssertTrue(original === first)
        guard case .unchanged = binding.update(first, isMorphing: false) else { return XCTFail() }

        func lookup() -> Element? {
            XCTFail("The morph owns the container")
            return nil
        }
        guard case .unchanged = binding.update(lookup(), isMorphing: true) else { return XCTFail() }
        XCTAssertTrue(binding.isPresented)
        guard case let .attach(replacement) = binding.update(second, isMorphing: false) else { return XCTFail() }
        XCTAssertTrue(replacement === second)
    }

    func testDisappearingElementDetachesOnceEvenAfterDeallocation() throws {
        let document = try LoomCompiler.compile("Rect()")
        var binding = ModalContainerBinding()
        weak var observed: Element?
        do {
            let element = try XCTUnwrap(LoomTestPage(document: document).root)
            observed = element
            guard case .attach = binding.update(element, isMorphing: false) else { return XCTFail() }
        }
        XCTAssertNil(observed)
        XCTAssertTrue(binding.isPresented)
        guard case .detach = binding.update(nil, isMorphing: false) else { return XCTFail() }
        XCTAssertFalse(binding.isPresented)
        guard case .unchanged = binding.update(nil, isMorphing: false) else { return XCTFail() }
    }
}
