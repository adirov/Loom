#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class SecondaryPressTests: XCTestCase {
    private final class Catcher: LoomHostView {
        var points: [CGPoint] = []
        override func rightMouseDown(with event: LoomInputEvent) { points.append(event.locationInWindow) }
    }

    private let window = LoomViewWindow(size: CGSize(width: 200, height: 200))
    private let parent = Catcher(frame: CGRect(x: 10, y: 20, width: 180, height: 180))
    private var emitted: [String] = []
    private var values: [Value] = []

    private func view(_ source: String) throws -> LoomView {
        window.root.addSubview(parent)
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 100, height: 100), trust: .app)
        parent.addSubview(view)
        view.onEmit = { [unowned self, unowned view] name, arguments in
            emitted.append(name + (view.menuEvent == nil ? "" : " event"))
            values = arguments
        }
        return view
    }

    private func press(_ host: LoomHostView, _ x: CGFloat, _ y: CGFloat) {
        let event = InputEventStub()
        (event.eventKind, event.locationInWindow) = (.secondaryDown, CGPoint(x: x + 10, y: y + 20))
        host.rightMouseDown(with: event)
    }

    func testAPlainHostPassesTheSecondaryPressOn() {
        window.root.addSubview(parent)
        let inner = LoomHostView(frame: CGRect(x: 0, y: 0, width: 50, height: 50)), next = Catcher(frame: .zero)
        parent.addSubview(inner)
        press(inner, 5, 6)
        XCTAssertEqual(parent.points, [CGPoint(x: 15, y: 26)])
        inner.nextResponder = next
        press(inner, 5, 6)
        XCTAssertEqual([parent.points.count, next.points.count], [1, 1])
    }

    func testTheMenuOfTheElementUnderThePressOpens() throws {
        let view = try view("""
        VStack(spacing: 0) {
            VStack(spacing: 0) { Rect().frame(width: 100, height: 20) Rect().frame(width: 100, height: 20).onMenu { emit("inner", x, y, rootX, rootY) } }.onMenu { emit("outer") }
            Rect().frame(width: 100, height: 20).disabled().onMenu { emit("off") }
            Spacer()
        }
        """)
        press(view, 5, 5)
        press(view, 5, 30)
        XCTAssertEqual(emitted, ["outer event", "inner event"])
        XCTAssertEqual(values, [.double(5), .double(10), .double(5), .double(30)])
        XCTAssertNil(view.menuEvent)
        XCTAssertEqual(parent.points, [])
        press(view, 5, 50)
        XCTAssertEqual(emitted.count, 2)
        XCTAssertEqual(parent.points, [CGPoint(x: 15, y: 70)])
    }

    func testTheHostAnswersBeforeTheDocument() throws {
        let view = try view("Rect().frame(width: 100, height: 100).onMenu { emit(\"menu\") }")
        var points: [CGPoint] = [], takes = true
        view.onHostSecondaryPointer = { points.append($1); return takes }
        press(view, 30, 40)
        XCTAssertEqual(points, [CGPoint(x: 30, y: 40)])
        XCTAssertEqual(emitted, [])
        takes = false
        press(view, 30, 40)
        XCTAssertEqual(emitted, ["menu event"])
        XCTAssertEqual(parent.points, [])
    }

    func testABusyElementKeepsItsMenuClosed() throws {
        let view = try view("VStack { Rect().frame(width: 100, height: 100).onMenu { emit(\"menu\") } }.busy(true)")
        press(view, 30, 40)
        XCTAssertEqual(emitted, [])
        XCTAssertEqual(parent.points.count, 1)
    }

    func testAViewThatLeavesSpeakingToItsSubviewsHidesItsElements() throws {
        let view = try view("Text(\"Hidden\")")
        XCTAssertFalse(view.hidesElementsFromAccessibility)
        view.usesAppKitAccessibility = true
        XCTAssertTrue(view.hidesElementsFromAccessibility)
        XCTAssertFalse(view.isAccessibilityHidden)
        view.usesAppKitAccessibility = false
        view.hideFromAccessibility()
        XCTAssertTrue(view.hidesElementsFromAccessibility)
    }
}
#endif
