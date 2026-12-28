import LoomCore
@testable import LoomUI
import XCTest

final class DocumentModalMembersTests: XCTestCase {
    private final class Window: LoomHostWindow {
        var frame = CGRect.zero
        var windowNumber = 1
        var backingScaleFactor: CGFloat = 2
        var isKeyWindow = true
        var focusTarget: LoomFocusTarget?
        func convertPoint(toScreen point: CGPoint) -> CGPoint { point }
        func convertPoint(fromScreen point: CGPoint) -> CGPoint { point }
        func makeKeyAndOrderFront(_ sender: Any?) {}
    }

    private final class Sheet: DocumentModalMember {
        let hostWindow: LoomHostWindow
        var isClosing = false
        var isPassive = false
        var isAttached = true
        var values: [String: Value] = ["full": .bool(false), "blur": .bool(false), "dimAlpha": .double(0.5)]
        var log: [String] = []

        init(_ window: LoomHostWindow, blurs: Bool = false, alpha: Double = 0.5) {
            hostWindow = window
            values["blur"] = .bool(blurs)
            values["dimAlpha"] = .double(alpha)
        }

        func state(_ key: String) -> Value? { values[key] }
        func showBlur(_ shown: Value) { log.append("blur \(shown == .bool(true))") }
        func handOver(_ arguments: [Value]) { log.append("handOver \(arguments[0] == .bool(true)) \(arguments[1].asDouble ?? -1)") }
    }

    private final class Monitor: LoomEventMonitor {
        let name: String
        let cancelled: (String) -> Void

        init(_ name: String, _ cancelled: @escaping (String) -> Void) {
            self.name = name
            self.cancelled = cancelled
        }

        func cancel() { cancelled(name) }
    }

    private func stack(_ sheets: [Sheet]) -> ModalStack<Sheet> {
        var stack = ModalStack<Sheet>()
        sheets.forEach { stack.push($0) }
        return stack
    }

    func testOnlyTheTopModalOfAWindowReceivesInput() {
        let first = Window(), second = Window()
        let below = Sheet(first), above = Sheet(first), elsewhere = Sheet(second)
        let stack = stack([below, above, elsewhere])
        for input in [LoomDocumentModal.Input.press, .escape, .enter, .key] {
            XCTAssertFalse(stack.receives(input, below, in: first))
            XCTAssertTrue(stack.receives(input, above, in: first))
            XCTAssertTrue(stack.receives(input, elsewhere, in: second))
        }
    }

    func testAPassivePreviewLeavesEverythingButEscapeToTheModalBelow() {
        let window = Window()
        let below = Sheet(window), preview = Sheet(window)
        preview.isPassive = true
        let stack = stack([below, preview])
        for input in [LoomDocumentModal.Input.press, .enter, .key] {
            XCTAssertTrue(stack.receives(input, below, in: window))
            XCTAssertFalse(stack.receives(input, preview, in: window))
        }
        XCTAssertFalse(stack.receives(.escape, below, in: window))
        XCTAssertTrue(stack.receives(.escape, preview, in: window))
    }

    func testAClosingModalStillReceivesInputAfterItLeftTheStack() {
        let window = Window()
        let below = Sheet(window), closing = Sheet(window)
        let stack = stack([below])
        XCTAssertFalse(stack.receives(.press, closing, in: window))
        closing.isClosing = true
        XCTAssertTrue(stack.receives(.press, closing, in: window))
        XCTAssertTrue(stack.receives(.press, below, in: window))
    }

    func testAnEventOfAnotherWindowIsNoInput() {
        let window = Window(), event = InputEventStub(.keyDown, key: 53)
        XCTAssertNil(LoomDocumentModal.Input(event, in: window))
        event.eventWindow = Window()
        XCTAssertNil(LoomDocumentModal.Input(event, in: window))
        event.eventWindow = window
        XCTAssertEqual(LoomDocumentModal.Input(event, in: window), .escape)
    }

    func testAPressIsNeverReadAsTheKeyWithTheSameCode() {
        let window = Window(), event = InputEventStub(.primaryDown, in: window, key: 53)
        for kind in [LoomEventKind.primaryDown, .secondaryDown] {
            event.eventKind = kind
            XCTAssertEqual(LoomDocumentModal.Input(event, in: window), .press)
        }
        event.eventKind = .keyDown
        event.keyCode = 36
        XCTAssertEqual(LoomDocumentModal.Input(event, in: window), .enter)
        event.keyCode = 0
        XCTAssertEqual(LoomDocumentModal.Input(event, in: window), .key)
    }

    func testAModalHasOneMonitorAndTheOldOneIsCancelledFirst() {
        let window = Window()
        let first = Sheet(window), second = Sheet(window)
        var log: [String] = []
        var monitors = ModalInputMonitors()
        func monitor(_ name: String) -> LoomEventMonitor {
            log.append("make \(name)")
            return Monitor(name) { log.append("cancel \($0)") }
        }
        monitors.replace(for: first) { monitor("a") }
        monitors.replace(for: second) { monitor("b") }
        monitors.replace(for: first) { monitor("c") }
        XCTAssertEqual(log, ["make a", "make b", "cancel a", "make c"])
        monitors.remove(for: first)
        monitors.remove(for: first)
        XCTAssertEqual(log, ["make a", "make b", "cancel a", "make c", "cancel c"])
        monitors.remove(for: second)
        XCTAssertEqual(log.last, "cancel b")
    }

    func testOnlyTheLastBlurOfTheWindowIsShown() {
        let window = Window()
        let below = Sheet(window, blurs: true), above = Sheet(window, blurs: true), elsewhere = Sheet(Window(), blurs: true)
        LoomDocumentModal.syncBackdrops(among: [below, elsewhere, above], in: window, changing: above, closing: false, animated: true)
        XCTAssertEqual(below.log, ["blur false"])
        XCTAssertEqual(above.log, ["blur true"])
        XCTAssertEqual(elsewhere.log, [])
        LoomDocumentModal.syncBackdrops(among: [below, elsewhere, above], in: window, changing: above, closing: true, animated: true)
        XCTAssertEqual(below.log, ["blur false", "blur true"])
        XCTAssertEqual(above.log, ["blur true"])
    }

    func testTheNextDimmedModalOfTheSameWindowTakesTheDimOver() {
        let window = Window()
        let below = Sheet(window, alpha: 0.3), elsewhere = Sheet(Window(), alpha: 0.4), above = Sheet(window, alpha: 0.6)
        LoomDocumentModal.syncBackdrops(among: [below, elsewhere, above], in: window, changing: above, closing: true, animated: true)
        XCTAssertEqual(below.log, ["handOver true 0.6"])
        XCTAssertEqual(elsewhere.log, [])
        XCTAssertEqual(above.log, [])
    }

    func testAModalWithoutASuperviewKeepsItsDim() {
        let window = Window()
        let below = Sheet(window, alpha: 0.3), above = Sheet(window, alpha: 0.6)
        below.isAttached = false
        LoomDocumentModal.syncBackdrops(among: [below, above], in: window, changing: above, closing: false, animated: true)
        XCTAssertEqual(below.log, [])
        below.isAttached = true
        below.values["full"] = .bool(true)
        LoomDocumentModal.syncBackdrops(among: [below, above], in: window, changing: above, closing: false, animated: true)
        XCTAssertEqual(below.log, [])
    }
}
