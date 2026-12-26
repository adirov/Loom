@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import LoomNavigation
import LoomUI
import XCTest

final class NativeControlStageTests: XCTestCase {
    private final class Input: LoomNativeTextInput, LoomHostProvider, LoomFocusProvider {
        let field = LoomHostView(frame: .zero)
        var nativeHost: LoomHost { field }
        var focusTarget: LoomFocusTarget? { field }
        var onSubmit: ((String) -> Void)?
        var shakes = 0
        func update(_ element: Element, theme: LoomTheme, animated: Bool) { field.backgroundColor = theme.isDark ? .white : .black }
        func shake() { shakes += 1 }
    }

    private let size = CGSize(width: 200, height: 80)
    private let source = """
    state name = "Hosted"
    state city = "Drawn"
    VStack(spacing: 0) {
        TextField("Name", text: $name).frame(width: 200, height: 40).accessibilityLabel("Name").id("name")
        SearchField("City", text: $city).frame(width: 200, height: 40).accessibilityLabel("City").id("city")
    }
    """
    private var stage: DesktopStage!
    private var drew = false

    override func setUp() {
        super.setUp()
        DesktopStage.install()
        prepareDesktopText()
        (drew, Desktop.drawsFrames) = (Desktop.drawsFrames, true)
    }

    override func tearDown() {
        Desktop.leaveStage()
        Desktop.drawsFrames = drew
        stage = nil
        super.tearDown()
    }

    private func context(_ theme: LoomTheme = .light, hosted input: Input?) -> LoomUIContext {
        LoomUIContext(theme: theme, localize: { $0 }, nativeControls: [.textField], makeNativeControl: input.map { input in { element, _ in element.kind == .textField ? input : nil } },
                      measureNativeControl: { element, _ in element.style.id == "tall" ? CGSize(width: 50, height: 61) : nil })
    }

    private func show(_ source: String, _ context: LoomUIContext) throws -> (view: LoomView, screen: Screen) {
        let window = LoomViewWindow(size: size)
        let view = LoomView(document: try LoomCompiler.compile(source), context: context, frame: window.root.bounds, trust: .app)
        view.backgroundToken = "clear"
        window.root.addSubview(view)
        stage = try DesktopStage(window, title: "Loom")
        stage.show()
        stage.arrange(in: size, scale: 1, time: 0)
        view.updateNow()
        return (view, try XCTUnwrap(view.surface as? Screen))
    }

    private func hold(_ source: String, in input: Input, _ size: CGSize) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile(source), frame: CGRect(origin: .zero, size: size), trust: .app)
        input.field.addSubview(view)
        return view
    }

    private func draw() {
        for _ in 0..<3 { frame(Float(size.width), Float(size.height), 1, LoomHostClock.now) }
    }

    private func ink(_ view: LoomView, _ rows: Range<Int>) throws -> Int {
        let image = try XCTUnwrap(view.snapshotImage(scale: 1))
        return rows.reduce(0) { found, y in found + (0..<image.width).filter { image.pixels[y * image.bytesPerRow + $0 * 4 + 3] > 0 }.count }
    }

    func testTheDocumentDrawsNothingWhereAControlStands() throws {
        for theme in [LoomTheme.light, .dark] {
            let (view, _) = try show(source, context(theme, hosted: Input()))
            XCTAssertEqual(try ink(view, 0..<40), 0)
            XCTAssertGreaterThan(try ink(view, 40..<80), 0)
            view.update(context: context(theme, hosted: nil))
            XCTAssertGreaterThan(try ink(view, 0..<40), 0)
        }
    }

    func testAControlIsMeasuredByItsHostOnlyWhileTheHostMakesIt() throws {
        let tall = "state name = \"\"\nVStack { TextField(\"Name\", text: $name).id(\"tall\") }"
        let (view, _) = try show(tall, context(hosted: Input()))
        XCTAssertEqual(view.element(id: "tall")?.frame.height, 61)
        view.update(context: context(hosted: nil))
        XCTAssertEqual(view.element(id: "tall")?.frame.height, 28)
    }

    func testFocusGoesToTheControlAndNotToAHiddenField() throws {
        let input = Input()
        let (view, screen) = try show(source, context(hosted: input))
        XCTAssertTrue(screen.focus(on: "city"))
        XCTAssertEqual(view.focusedFieldId, "city")
        XCTAssertTrue(screen.focus(on: "name"))
        XCTAssertTrue(view.window?.focusTarget === input.field)
        XCTAssertNil(screen.painter.field)
        XCTAssertEqual(view.focusedFieldId, "name")
        XCTAssertTrue(screen.focus(on: "city"))
        XCTAssertFalse(view.window?.focusTarget === input.field)
        XCTAssertEqual(view.focusedFieldId, "city")
    }

    func testAViewMayUpdateWhileTheFieldOfItsFormerDocumentLosesTheFocus() throws {
        let input = Input(), (view, screen) = try show(source, context(hosted: input))
        XCTAssertTrue(screen.focus(on: "name"))
        var updates = 0
        let observer = NotificationCenter.default.addObserver(forName: LoomViewWindow.didChangeFocusNotification, object: view.window, queue: nil) { _ in
            updates += 1
            view.update(context: self.context(.dark, hosted: input))
        }
        defer { NotificationCenter.default.removeObserver(observer) }
        view.update(context: context(hosted: input), document: try LoomCompiler.compile(source.replacingOccurrences(of: "City", with: "Town")))
        XCTAssertEqual(updates, 1)
        XCTAssertNil(view.window?.focusTarget)
        XCTAssertTrue(input.field.superview === view)
    }

    func testAClickReachesAViewAboveNativesAndNotTheHostedControlUnderIt() throws {
        for (cover, taps) in [("", 0), (".aboveNatives()", 1)] {
            let input = Input(), inner = try hold("state taps = 0\nRect().fill(\"#ffffff\").frame(width: 200, height: 80).onTap { taps = taps + 1 }", in: input, size)
            let (view, _) = try show("""
            state name = ""
            state taps = 0
            ZStack {
                TextField("Name", text: $name).frame(width: 200, height: 80).id("name")
                Rect().fill("#336699").frame(width: 100, height: 40).onTap { taps = taps + 1 }\(cover)
            }
            """, context(hosted: input))
            draw()
            stage.screen.down(CGPoint(x: 100, y: 40), button: 0, clicks: 1, modifiers: 0)
            stage.screen.up(CGPoint(x: 100, y: 40), button: 0, clicks: 1, modifiers: 0)
            XCTAssertEqual(view.runtime.value(of: "taps"), .int(taps), cover)
            XCTAssertEqual(inner.runtime.value(of: "taps"), .int(1 - taps), cover)
        }
    }

    func testAHostedControlFollowsTheAccessibilityRoleAroundIt() throws {
        for (role, quiet, reading) in [("groupWithChildren", ["amber leaf"], ["amber leaf"]), ("sensitive", [], ["amber leaf"]), ("none", [], [])] {
            let input = Input()
            _ = try hold("Text(\"amber leaf\")", in: input, CGSize(width: 200, height: 28))
            _ = try show("state name = \"\"\nVStack { TextField(\"Name\", text: $name).id(\"name\") }.accessibility(role: \"\(role)\")", context(hosted: input))
            draw()
            func read(_ sensitive: Bool) -> [String] { stage.screen.accessNodes(readsSensitive: sensitive).map(\.label).filter { !$0.isEmpty } }
            XCTAssertEqual(read(false), quiet, role)
            XCTAssertEqual(read(true), reading, role)
        }
    }

    func testTheScreenReaderFindsTheFieldOnlyOnce() throws {
        let (view, screen) = try show(source, context(hosted: Input()))
        XCTAssertEqual(screen.accessNodes().map(\.label), ["City"])
        view.update(context: context(hosted: nil))
        XCTAssertEqual(screen.accessNodes().map(\.label), ["Name", "City"])
    }

    func testShakeWholeMovesContainerAndHostedControlTogetherAndBeepsOnce() throws {
        let inside = Input(), outside = Input()
        let beep = Screen.beep
        var beeps = 0
        Screen.beep = { beeps += 1 }
        defer { Screen.beep = beep }
        let context = LoomUIContext(theme: .light, localize: { $0 }, nativeControls: [.textField], makeNativeControl: { element, _ in
            guard element.kind == .textField else { return nil }
            return element.style.id == "inside" ? inside : outside
        })
        let (view, screen) = try show("""
        state a = ""
        state b = ""
        VStack(spacing: 0) {
            HStack { TextField("Inside", text: $a).frame(width: 120, height: 30).id("inside") }.frame(width: 180, height: 40).background(.card).id("card")
            TextField("Outside", text: $b).frame(width: 120, height: 30).id("outside")
        }
        """, context)
        let card = try XCTUnwrap(screen.element(withId: "card"))
        let now = 5.0
        LoomHostMotion.now = { now }
        view.shakeWhole(id: "card")
        XCTAssertEqual(beeps, 1)
        frame(Float(size.width), Float(size.height), 1, now)
        XCTAssertEqual(beeps, 1)
        XCTAssertEqual(try XCTUnwrap(screen.painter.shakes.offset(card, at: now)), -LoomShakeMotion.distance)
        XCTAssertEqual(Double(inside.field.shownFrame.minX - inside.field.frame.minX), -LoomShakeMotion.distance, accuracy: 0.01)
        XCTAssertEqual(Double(outside.field.shownFrame.minX - outside.field.frame.minX), 0)
        XCTAssertEqual(inside.shakes, 0)
        XCTAssertFalse(view.window?.focusTarget === inside.field)
    }
}
