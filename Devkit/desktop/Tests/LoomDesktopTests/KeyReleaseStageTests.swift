@testable import LoomDesktop
@testable import LoomRenderer
import LoomCore
import LoomNavigation
import LoomUI
import XCTest

final class KeyReleaseStageTests: WindowStageTestCase {
    override var size: CGSize { CGSize(width: 200, height: 200) }
    override var title: String { "Story" }
    private var heard: [String] = []

    override func tearDown() {
        key(1, 0, 0)
        super.tearDown()
    }

    func testAWindowHearsAReleasedKeyWithoutAFocusedView() throws {
        window.router.setKey(49, with: self, priority: .modal) { [unowned self] _ in
            heard.append("down")
            return .invoked
        }
        window.router.setPointer(.keyUp, with: self, priority: .modal) { [unowned self] in
            heard.append("up \($0.keyCode)")
            return .invokeNext
        }
        for _ in 0..<2 {
            try press("space")
            keyUp("space")
        }
        XCTAssertEqual(heard, ["down", "up 49", "down", "up 49"])
    }

    func testAHeldReturnKeyStaysWithThePartOfTheWindowItWasPressedIn() throws {
        let chat = NSObject(), question = NSObject()
        func show(_ part: NSObject, _ name: String) {
            window.router.setResponder(with: part, priority: .modal) { nil }
            window.router.setKey(36, with: part, priority: .modal) { [unowned self] _ in heard.append(name); return .invoked }
        }
        show(chat, "chat")
        for modifiers: UInt32 in [0, 32, 48] { try press("enter", modifiers) }
        show(question, "question")
        for modifiers: UInt32 in [32, 48] { try press("enter", modifiers) }
        XCTAssertEqual(heard, ["chat", "chat", "chat"])
        for modifiers: UInt32 in [0, 32] { try press("enter", modifiers) }
        window.router.removeAll(of: question)
        for modifiers: UInt32 in [32, 0] { try press("enter", modifiers) }
        XCTAssertEqual(heard.dropFirst(3), ["question", "question", "chat"])
    }

    func testAReleasedKeyLeavesTheHeldModifiers() throws {
        let monitor = LoomPortableInput.shared.monitor([.keyUp]) { [unowned self] in
            heard.append($0.eventModifiers.contains(.shift) ? "with Shift" : "alone")
            return false
        }
        defer { monitor.cancel() }
        key(1, 0, 1)
        try press("left", 1)
        keyUp("left")
        XCTAssertEqual(LoomPortableInput.shared.modifiers, .shift)
        key(1, 0, 0)
        keyUp("right")
        XCTAssertEqual(heard, ["with Shift", "alone"])
    }
}
