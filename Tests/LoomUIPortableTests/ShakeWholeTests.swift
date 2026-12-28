#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
import LoomNavigation
@testable import LoomUI
import XCTest

final class ShakeWholeTests: HeldMotionTestCase {
    private final class Surface: TestSurface, LoomViewSurface {
        var shakes: [(id: String, silent: Bool)] = []
        var wholeShakes: [(id: String, silent: Bool)] = []

        func wantShake(_ id: String, whole: Bool, silent: Bool) { whole ? wholeShakes.append((id, silent)) : shakes.append((id, silent)) }
    }

    private final class ShakeInput: LoomSecretInput, LoomHostProvider, LoomFocusProvider {
        let field = LoomHostView(frame: .zero)
        var nativeHost: LoomHost { field }
        var focusTarget: LoomFocusTarget? { field }
        var onSubmit: ((String) -> Void)?
        var shakes: [Bool] = []
        var secretText = ""

        func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
        func shake() { shakes.append(false) }
        func shake(silent: Bool) { shakes.append(silent) }
        func setSecretText(_ text: String) { secretText = text }
        func submitSecretText() { onSubmit?(secretText) }
    }

    private var inputs: [String: ShakeInput] = [:]
    private var surface: Surface?
    private var beeps = 0
    private var savedSurface: ((LoomViewSurfaceRequest) -> LoomViewSurface?)?
    private var savedBeep: (() -> Void)?

    override func setUp() {
        super.setUp()
        inputs = [:]
        surface = nil
        now = 5.0
        beeps = 0
        savedSurface = LoomView.makeSurface
        savedBeep = LoomModalMorph.beep
        LoomView.makeSurface = { [weak self] request in
            let made = Surface(plain: request)
            self?.surface = made
            return made
        }
        LoomModalMorph.beep = { [unowned self] in self.beeps += 1 }
    }

    override func tearDown() {
        LoomView.makeSurface = savedSurface
        if let savedBeep { LoomModalMorph.beep = savedBeep }
        surface = nil
        inputs = [:]
        super.tearDown()
    }

    private func makeView() throws -> (LoomView, LoomViewWindow) {
        let doc = try LoomCompiler.compile("""
        state a = "125"
        state b = ""
        VStack {
            HStack(spacing: 6) {
                Rect().frame(width: 24, height: 20)
                TextField("amount", text: $a).id("amount").frame(height: 20).fillWidth()
            }.id("card").padding(10).frame(height: 40).fillWidth().background(.card).cornerRadius(10)
            HStack {
                Rect().frame(width: 10, height: 10).background(.accent).id("dot")
                Text("plain")
            }.id("bare")
            TextField("other", text: $b).id("other").frame(height: 20)
            TextField("secret").secretField("auth.password").frame(height: 20)
            HStack { Media("richField").id("rich").frame(width: 80, height: 20) }.id("inputBar")
        }
        """)
        let context = LoomUIContext(theme: .light, localize: { $0 }, nativeControls: [.textField], makeNativeControl: { [weak self] element, _ in
            guard element.kind == .textField else { return nil }
            let input = ShakeInput()
            self?.inputs[element.style.placeholder] = input
            return input
        })
        let window = LoomViewWindow(size: CGSize(width: 300, height: 200))
        let view = LoomView(document: doc, context: context, frame: window.root.bounds, media: { [weak self] element, _ in
            let input = ShakeInput()
            self?.inputs[element.style.image] = input
            return input
        }, trust: .app)
        window.root.addSubview(view)
        view.updateNow()
        return (view, window)
    }

    func testTheContainerAndTheNativeViewsInsideItShakeTogetherAndNothingElse() throws {
        let (view, window) = try makeView()
        let inside = try XCTUnwrap(inputs["amount"])
        let outside = try XCTUnwrap(inputs["other"])
        let surface = try XCTUnwrap(self.surface)
        view.shakeWhole(id: "card")
        XCTAssertEqual(beeps, 1)
        XCTAssertEqual(surface.wholeShakes.map(\.id), ["card"])
        XCTAssertEqual(surface.wholeShakes.map(\.silent), [true])
        XCTAssertTrue(surface.shakes.isEmpty)
        XCTAssertEqual(inside.field.pose?()?.offset.x ?? 0, -LoomShakeMotion.distance, accuracy: 0.01)
        XCTAssertEqual(outside.field.pose?()?.offset.x ?? 0, 0)
        XCTAssertTrue(inside.shakes.isEmpty)
        XCTAssertFalse(window.focusTarget === inside.field)
        pass(LoomShakeMotion.step)
        XCTAssertEqual(inside.field.pose?()?.offset.x ?? 0, LoomShakeMotion.distance, accuracy: 0.2)
        pass(LoomShakeMotion.duration)
        XCTAssertEqual(inside.field.pose?()?.offset.x ?? 0, 0)
    }

    func testShakeWholeOnAHostedTextFieldShakesItsHostWithoutSelectingOrFocusing() throws {
        let (view, window) = try makeView()
        let inside = try XCTUnwrap(inputs["amount"])
        let outside = try XCTUnwrap(inputs["other"])
        let surface = try XCTUnwrap(self.surface)
        view.shakeWhole(id: "amount")
        XCTAssertEqual(beeps, 1)
        XCTAssertEqual(surface.wholeShakes.map(\.id), ["amount"])
        XCTAssertEqual(inside.field.pose?()?.offset.x ?? 0, -LoomShakeMotion.distance, accuracy: 0.01)
        XCTAssertEqual(outside.field.pose?()?.offset.x ?? 0, 0)
        XCTAssertTrue(inside.shakes.isEmpty)
        XCTAssertFalse(window.focusTarget === inside.field)
    }

    func testABareContainerRequestsWholeShakeWithoutTouchingHostedFields() throws {
        let (view, _) = try makeView()
        let surface = try XCTUnwrap(self.surface)
        view.shakeWhole(id: "bare")
        XCTAssertEqual(beeps, 1)
        XCTAssertEqual(surface.wholeShakes.map(\.id), ["bare"])
        XCTAssertEqual(inputs["amount"]?.field.pose?()?.offset.x ?? 0, 0)
        XCTAssertEqual(inputs["other"]?.field.pose?()?.offset.x ?? 0, 0)
    }

    func testAnUnknownIdOnlyBeeps() throws {
        let (view, _) = try makeView()
        let surface = try XCTUnwrap(self.surface)
        view.shakeWhole(id: "missing")
        XCTAssertEqual(beeps, 1)
        XCTAssertTrue(surface.wholeShakes.isEmpty)
        XCTAssertEqual(inputs["amount"]?.field.pose?()?.offset.x ?? 0, 0)
    }

    func testShakeResolvesWrappedAndSecretHostedInputs() throws {
        let (view, _) = try makeView()
        let inside = try XCTUnwrap(inputs["amount"])
        let secret = try XCTUnwrap(inputs["secret"])
        let surface = try XCTUnwrap(self.surface)
        view.shake(id: "card")
        view.shake(id: "card", silent: true)
        view.shake(id: "auth.password")
        view.shake(id: "auth.password", silent: true)
        XCTAssertEqual(inside.shakes, [false, true])
        XCTAssertEqual(secret.shakes, [false, true])
        XCTAssertTrue(surface.shakes.isEmpty)
    }

    func testShakeWholeMovesMediaHostedInputInsideContainerWithoutSelecting() throws {
        let (view, window) = try makeView()
        let rich = try XCTUnwrap(inputs["richField"])
        let other = try XCTUnwrap(inputs["other"])
        let surface = try XCTUnwrap(self.surface)
        view.shakeWhole(id: "inputBar")
        XCTAssertEqual(beeps, 1)
        XCTAssertEqual(surface.wholeShakes.map(\.id), ["inputBar"])
        XCTAssertEqual(rich.field.pose?()?.offset.x ?? 0, -LoomShakeMotion.distance, accuracy: 0.01)
        XCTAssertEqual(other.field.pose?()?.offset.x ?? 0, 0)
        XCTAssertTrue(rich.shakes.isEmpty)
        XCTAssertFalse(window.focusTarget === rich.field)
        view.shake(id: "rich")
        view.shake(id: "rich", silent: true)
        XCTAssertEqual(rich.shakes, [false, true])
    }
}
#endif
