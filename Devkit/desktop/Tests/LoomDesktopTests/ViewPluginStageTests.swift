@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import LoomNavigation
import LoomUI
import XCTest

final class ViewPluginStageTests: OpenStageTestCase {
    private final class Plugin: LoomViewPlugin {
        var log: [String] = [], takes = true
        private func note(_ entry: String) -> Bool { log.append(entry); return takes }
        func didRender(_ view: LoomView) {}
        func detach(_ view: LoomView) {}
        func mouseDown(_ view: LoomView, at point: CGPoint, event: LoomInputEvent) -> Bool { note("press") }
        func mouseDragged(_ view: LoomView, at point: CGPoint) -> Bool { note("drag") }
        func mouseUp(_ view: LoomView, at point: CGPoint) -> Bool { note("release") }
        func scrollWheel(_ view: LoomView, at point: CGPoint, event: LoomInputEvent) -> Bool { note("\(Int(point.x)),\(Int(point.y)) by \(Int(event.scrollingDeltaY))") }
        func keyDown(_ view: LoomView, event: LoomInputEvent) -> Bool { note("down \(LoomPlugins.keyName(event))") }
        func keyUp(_ view: LoomView, event: LoomInputEvent) -> Bool { note("up \(LoomPlugins.keyName(event))") }
    }

    private static let factory: Void = LoomPlugins.register { _, document in document.meta["stagePlugin"]?.isTruthy == true ? Plugin() : nil }

    private var view: LoomView!
    private var plugin: Plugin!

    override func setUpWithError() throws {
        try super.setUpWithError()
        Self.factory
        window = LoomViewWindow(size: CGSize(width: 200, height: 200))
        view = LoomView(document: try LoomCompiler.compile("meta stagePlugin = true\nScrollView { Rect().frame(width: 100, height: 400) }.id(\"feed\").frame(width: 100, height: 100)"),
                        context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 10, y: 20, width: 100, height: 100), trust: .app)
        window.root.addSubview(view)
        view.updateNow()
        plugin = try XCTUnwrap(view.plugin(Plugin.self))
        stage = try DesktopStage(window, title: "Loom")
        stage.show()
        draw()
    }

    override func tearDown() {
        (view, plugin) = (nil, nil)
        super.tearDown()
    }

    private func draw() { stageFrames(CGSize(width: 200, height: 200), 2, step: 0.5) }

    func testAPluginHoldsBackTheTouchpadAndTheWheel() throws {
        let feed = try XCTUnwrap(view.scrollElement(id: "feed")), point = CGPoint(x: 40, y: 60), rests = Screen.endsScrollAtRest
        defer { Screen.endsScrollAtRest = rests }
        Screen.endsScrollAtRest = false
        for precise in [true, false] {
            (plugin.log, plugin.takes) = ([], true)
            scroll(Float(point.x), Float(point.y), 0, precise ? -30 : -30 * Float(Screen.wheelLineHeight), precise)
            draw()
            XCTAssertEqual(stage.endScroll(.ended), false)
            XCTAssertEqual(plugin.log, precise ? ["30,40 by -30", "30,40 by 0"] : ["30,40 by -30"])
            XCTAssertEqual(feed.scrollOffset.y, 0)
        }
        plugin.takes = false
        scroll(Float(point.x), Float(point.y), 0, -30, true)
        draw()
        XCTAssertEqual(feed.scrollOffset.y, 30)
    }

    func testAPluginThatHoldsAPressHearsTheWheelMoveTheList() throws {
        let feed = try XCTUnwrap(view.scrollElement(id: "feed"))
        mouse(1, 40, 60, 0, 1, 0)
        plugin.takes = false
        scroll(40, 60, 0, -30 * Float(Screen.wheelLineHeight), false)
        draw()
        XCTAssertGreaterThan(feed.scrollOffset.y, 0)
        plugin.takes = true
        mouse(0, 52, 60, 1, 0, 0)
        mouse(2, 52, 60, 0, 1, 0)
        XCTAssertEqual(plugin.log, ["press", "30,40 by -30", "drag", "release"])
    }

    func testAPluginOfTheFocusedViewTakesKeys() {
        XCTAssertFalse(stage.offersKey("left", modifiers: 0))
        window.makeFirstResponder(view)
        XCTAssertTrue(stage.offersKey("left", modifiers: 0))
        XCTAssertTrue(stage.offersKeyUp("left"))
        plugin.takes = false
        XCTAssertFalse(stage.offersKey("right", modifiers: 0))
        XCTAssertFalse(stage.offersKeyUp("right"))
        XCTAssertEqual(plugin.log, ["down left", "up left", "down right", "up right"])
    }

    func testAPluginHearsTheReleaseOfItsKeyBeforeTheWindow() {
        window.makeFirstResponder(view)
        window.router.setPointer(.keyUp, with: self, priority: .modal) { _ in .invoked }
        XCTAssertTrue(stage.offersKey("left", modifiers: 0))
        XCTAssertTrue(stage.offersKeyUp("left"))
        XCTAssertEqual(plugin.log, ["down left", "up left"])
    }
}
