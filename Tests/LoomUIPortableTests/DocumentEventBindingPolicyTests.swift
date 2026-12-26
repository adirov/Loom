import LoomCore
@testable import LoomUI
import XCTest

final class DocumentEventBindingPolicyTests: XCTestCase {
    func testFocusedFieldObservationAndMonitorNeed() {
        XCTAssertTrue(LoomDocumentEventBindingPolicy.shouldObserveFocusedField(hasWindow: true, hasFocusedFieldSlot: true))
        XCTAssertFalse(LoomDocumentEventBindingPolicy.shouldObserveFocusedField(hasWindow: false, hasFocusedFieldSlot: true))
        XCTAssertFalse(LoomDocumentEventBindingPolicy.shouldObserveFocusedField(hasWindow: true, hasFocusedFieldSlot: false))
        XCTAssertTrue(LoomDocumentEventBindingPolicy.needsWindowInputMonitor(hasWindow: true, isAppTrust: true, hasHandler: true))
        XCTAssertFalse(LoomDocumentEventBindingPolicy.needsWindowInputMonitor(hasWindow: true, isAppTrust: false, hasHandler: true))
    }

    func testMonitorTransition() {
        XCTAssertEqual(LoomDocumentEventBindingPolicy.monitorTransition(needed: true, installed: false), .install)
        XCTAssertEqual(LoomDocumentEventBindingPolicy.monitorTransition(needed: true, installed: true), .keep)
        XCTAssertEqual(LoomDocumentEventBindingPolicy.monitorTransition(needed: false, installed: true), .remove)
        XCTAssertEqual(LoomDocumentEventBindingPolicy.monitorTransition(needed: false, installed: false), .keep)
    }

    func testWindowInputMapping() {
        let scroll = LoomDocumentEventBindingPolicy.windowInput(eventKind: .scroll, dx: -1.5, dy: 2, phase: .began, precise: true, momentum: true)
        if case let .scroll(dx, dy, phase, precise, momentum) = scroll {
            XCTAssertEqual(dx, -1.5)
            XCTAssertEqual(dy, 2)
            XCTAssertEqual(phase, .began)
            XCTAssertTrue(precise)
            XCTAssertTrue(momentum)
        } else {
            XCTFail()
        }
        if case .primary(control: true) = LoomDocumentEventBindingPolicy.windowInput(eventKind: .primaryDown, control: true) {} else { XCTFail() }
        if case .context = LoomDocumentEventBindingPolicy.windowInput(eventKind: .secondaryDown) {} else { XCTFail() }
    }

    func testGestureMapping() {
        XCTAssertEqual(LoomDocumentEventBindingPolicy.gestureKind(for: .magnify), .magnify)
        XCTAssertEqual(LoomDocumentEventBindingPolicy.gestureKind(for: .rotate), .rotate)
        XCTAssertEqual(LoomDocumentEventBindingPolicy.gestureAmount(for: .magnify, magnification: 0.25, rotation: 2), 0.25)
        XCTAssertEqual(LoomDocumentEventBindingPolicy.gestureAmount(for: .rotate, magnification: 0.25, rotation: 2), 2)
    }
}
