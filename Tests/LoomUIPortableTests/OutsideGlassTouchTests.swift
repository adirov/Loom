import Foundation
import LoomCompiler
@testable import LoomCore
import LoomGeometry
import LoomNavigation
@_spi(LoomDesktop) @testable import LoomUI
import XCTest

final class OutsideGlassTouchTests: XCTestCase {
    private struct Call: Equatable {
        let id: String
        let transform: LoomTransform3D?
        let motion: LoomGlassPressMotion

        init(_ id: String, _ stretch: LoomGlassStretch?, _ motion: LoomGlassPressMotion) {
            (self.id, transform, self.motion) = (id, stretch?.transform, motion)
        }

        init(_ element: Element, _ transform: LoomTransform3D?, _ motion: LoomGlassPressMotion) {
            (id, self.transform, self.motion) = (element.style.id, transform, motion)
        }
    }

    private let lifted = LoomGlassStretch(scaleX: 1.1, scaleY: 1.1, tx: 0, ty: 0)
    private var calls: [Call] = []
    private var accepts = true

    private func hear(_ element: Element, _ transform: LoomTransform3D?, _ motion: LoomGlassPressMotion) -> Bool {
        calls.append(Call(element, transform, motion))
        return accepts
    }

    private func button() -> Element {
        let element = Element(node: 0, kind: .rect)
        element.frame = CGRect(x: 10, y: 20, width: 40, height: 40)
        return element
    }

    private func dragged(_ x: Double, _ y: Double) -> LoomGlassStretch {
        LoomGlassTouchPlan.stretch(size: CGSize(width: 40, height: 40), tracking: true, delta: CGPoint(x: x, y: y))
    }

    func testAPressLiftsFollowsThePointerAndLetsGo() throws {
        let button = button()
        let touch = try XCTUnwrap(LoomGlassPull(on: button, at: CGPoint(x: 15, y: 25), press: hear))
        XCTAssertEqual(calls, [Call("", lifted, .liftOn)])
        touch.drag(to: CGPoint(x: 45, y: 25))
        touch.drag(to: CGPoint(x: 15, y: 5))
        touch.end(animated: true)
        XCTAssertGreaterThan(dragged(30, 0).scaleX, 1.1)
        XCTAssertGreaterThan(dragged(30, 0).tx, 0)
        XCTAssertLessThan(dragged(0, -20).ty, 0)
        XCTAssertEqual(Array(calls.dropFirst()), [Call("", dragged(30, 0), .immediate), Call("", dragged(0, -20), .immediate), Call("", nil, .liftOff)])
    }

    func testAHostThatLeavesThePressIsAskedOnce() {
        accepts = false
        XCTAssertNil(LoomGlassPull(on: button(), at: .zero, press: hear))
        XCTAssertEqual(calls, [Call("", lifted, .liftOn)])
    }

    func testAButtonThatIsGoneIsNotPressedAgain() throws {
        var button: Element? = button()
        let touch = try LoomGlassPull(on: XCTUnwrap(button), at: .zero, press: hear)
        button = nil
        XCTAssertNil(try XCTUnwrap(touch).element)
        touch?.drag(to: CGPoint(x: 5, y: 0))
        touch?.end(animated: true)
        XCTAssertEqual(calls.count, 1)
    }

    #if LOOM_PORTABLE
    private let window = LoomViewWindow(size: CGSize(width: 200, height: 200))

    private func view(_ source: String) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: window.root.bounds, trust: .app)
        window.root.addSubview(view)
        view.externalGlassPress = hear
        view.updateNow()
        return view
    }

    func testOnlyAnEnabledButtonOutsideGlassReachesTheHost() throws {
        let view = try view("""
        VStack {
            Rect().frame(width: 40, height: 40).id("free").onTap { }
            Rect().frame(width: 40, height: 40).id("off").disabled(true).onTap { }
            ZStack { Rect().frame(width: 20, height: 20).id("inner").onTap { } }.frame(width: 60, height: 40).glass(interactive: true)
        }
        """)
        func press(_ id: String) throws { view.pressOutsideGlass(try XCTUnwrap(view.element(id: id)), at: .zero) }
        try press("inner")
        try press("off")
        XCTAssertEqual(calls, [])
        try press("free")
        XCTAssertEqual(calls, [Call("free", lifted, .liftOn)])
        try press("inner")
        XCTAssertEqual(calls, [Call("free", lifted, .liftOn), Call("free", nil, .immediate)])
    }

    func testAPressEndsWhenTheViewLeavesTheWindow() throws {
        let view = try view("VStack { Rect().frame(width: 40, height: 40).id(\"free\").onTap { } }")
        view.pressOutsideGlass(try XCTUnwrap(view.element(id: "free")), at: .zero)
        view.externalGlassPress = nil
        view.removeFromSuperview()
        view.releaseOutsideGlass()
        XCTAssertEqual(calls, [Call("free", lifted, .liftOn), Call("free", nil, .immediate)])
    }
    #endif
}
