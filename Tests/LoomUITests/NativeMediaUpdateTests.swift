import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private final class CountingMedia: EmptyControl {
    var updates = 0
    var lastName = ""
    init() { super.init(layerBacked: true) }
    override func update(_ element: Element, theme: LoomTheme, animated: Bool) {
        updates += 1
        lastName = element.style.image
    }
}

final class NativeMediaUpdateTests: XCTestCase {
    @MainActor func testAMediaControlIsUpdatedOnlyWhenItsElementChanges() throws {
        let view = try loomView("""
        state label = "a"
        state name = "first"
        state x = 0
        VStack {
            Text(label)
            Media(name).frame(width: 40, height: 40).offset(x: x)
        }
        """, width: 200, height: 200, trust: .app)
        let control = CountingMedia()
        view.media = { _, _ in control }
        let window = makeWindow(view, deferred: true)
        defer { window.close() }
        view.updateNow()
        let created = control.updates
        XCTAssertEqual(control.lastName, "first")
        view.updateNow()
        view.updateNow()
        view.runtime.set("label", .string("b"))
        view.updateNow()
        XCTAssertEqual(control.updates, created, "updates that leave the Media element alone don't reapply its control")
        view.runtime.set("x", .double(12))
        view.updateNow()
        let moved = control.updates
        XCTAssertEqual(moved, created + 1, "a Media element that moves reapplies its control")
        view.runtime.set("name", .string("second"))
        view.updateNow()
        XCTAssertEqual(control.updates, moved + 1, "a changed Media element reapplies its control")
        XCTAssertEqual(control.lastName, "second")
    }
}
