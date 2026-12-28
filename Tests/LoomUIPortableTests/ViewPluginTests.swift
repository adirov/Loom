import Foundation
import LoomCompiler
import LoomCore
import LoomNavigation
@_spi(LoomDesktop) @testable import LoomUI
import XCTest

final class ViewPluginTests: XCTestCase {
    private final class Plugin: LoomViewPlugin {
        let renderOrder: Int
        var log: [String] = [], takes = true
        init(_ order: Int) { renderOrder = order }
        private func note(_ entry: String) -> Bool { log.append(entry); return takes }
        func didRender(_ view: LoomView) {}
        func detach(_ view: LoomView) { log.append("detach") }
        func mouseMoved(_ view: LoomView, at point: CGPoint?) { log.append(point.map { "move \(Int($0.x)),\(Int($0.y))" } ?? "gone") }
        func scrollWheel(_ view: LoomView, at point: CGPoint, event: LoomInputEvent) -> Bool { note("wheel \(Int(point.x)),\(Int(point.y))") }
        func didScroll(_ view: LoomView, _ scroll: Element) { log.append("scrolled \(scroll.style.id) \(Int(scroll.scrollOffset.y))") }
        func keyDown(_ view: LoomView, event: LoomInputEvent) -> Bool { note("down \(LoomPlugins.keyName(event))") }
        func keyUp(_ view: LoomView, event: LoomInputEvent) -> Bool { note("up \(LoomPlugins.keyName(event))") }
    }

    private static let factories: Void = [20, 10].forEach { order in
        LoomPlugins.register { _, document in document.meta["orders"]?.asList?.contains(.int(order)) == true ? Plugin(order) : nil }
    }

    private func view(_ source: String) throws -> LoomView {
        Self.factories
        return LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 10, y: 10, width: 100, height: 100), trust: .app)
    }

    func testPluginsKeepTheirOrderAndLeaveWithTheirDocument() throws {
        let view = try view("meta orders = [10, 20]\nRect()"), plugins = view.plugins.compactMap { $0 as? Plugin }
        XCTAssertEqual(plugins.map(\.renderOrder), [10, 20])
        XCTAssertTrue(view.plugin(Plugin.self) === plugins.first)
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: try LoomCompiler.compile("Rect()"))
        XCTAssertEqual(plugins.map(\.log.last), ["detach", "detach"])
        XCTAssertNil(view.plugin(Plugin.self))
    }

#if LOOM_PORTABLE
    private final class Surface: TestSurface, LoomViewSurface {
        var heard: [LoomEventKind] = []
        func deliver(_ event: LoomInputEvent, at point: CGPoint) -> Bool { heard.append(event.eventKind); return false }
    }

    private let window = LoomViewWindow(size: CGSize(width: 200, height: 200))

    override func setUp() {
        super.setUp()
        LoomPortableInput.shared.isActive = true
    }

    override func tearDown() {
        LoomView.makeSurface = nil
        super.tearDown()
    }

    private func show(_ source: String) throws -> (LoomView, Plugin) {
        let view = try view("meta orders = [10]\n" + source)
        window.root.addSubview(view)
        view.updateNow()
        return (view, try XCTUnwrap(view.plugin(Plugin.self)))
    }

    private func event(_ kind: LoomEventKind, _ x: CGFloat = 30, _ y: CGFloat = 50, dy: CGFloat = 0, key: UInt16 = 0) -> InputEventStub {
        InputEventStub(kind, in: window, at: CGPoint(x: x, y: y), dy: dy, key: key)
    }

    func testAPluginHearsTheWheelAfterTheHostAndBeforeTheDocument() throws {
        let (view, plugin) = try show("Scroll { Rect().frame(width: 100, height: 400) }.id(\"feed\").frame(width: 100, height: 100)")
        let feed = try XCTUnwrap(view.scrollElement(id: "feed")), paths: [(LoomInputEvent) -> Bool] = [window.send, view.hostTakesWheel]
        for takes in paths {
            (plugin.log, plugin.takes) = ([], true)
            XCTAssertTrue(takes(event(.scroll, dy: -20)))
            XCTAssertEqual(plugin.log, ["wheel 20,40"])
            view.onHostScrollWheel = { _ in true }
            XCTAssertTrue(takes(event(.scroll, dy: -20)))
            XCTAssertEqual(plugin.log, ["wheel 20,40"])
            view.onHostScrollWheel = nil
        }
        XCTAssertEqual(feed.scrollOffset.y, 0)
        (plugin.log, plugin.takes) = ([], false)
        let wheel = event(.scroll, dy: -20)
        XCTAssertFalse(window.send(wheel))
        XCTAssertFalse(view.hostTakesWheel(wheel))
        XCTAssertEqual(plugin.log, ["wheel 20,40"])
    }

    func testAPluginHearsWhereTheDocumentScrolls() throws {
        let (view, plugin) = try show("Scroll { Rect().frame(width: 100, height: 400) }.id(\"feed\").frame(width: 100, height: 100)")
        let feed = try XCTUnwrap(view.scrollElement(id: "feed"))
        plugin.log = []
        view.scroll(feed, toOffset: 70, animated: false)
        view.advanceScrolling()
        XCTAssertEqual(plugin.log, ["scrolled feed 70"])
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: try LoomCompiler.compile("meta orders = [10]\nRect()"))
        XCTAssertEqual(view.scrollObservers.entries.count, 1)
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: try LoomCompiler.compile("Rect()"))
        XCTAssertTrue(view.scrollObservers.entries.isEmpty)
    }

    func testAPluginFollowsThePointerWithoutASecondHover() throws {
        LoomView.makeSurface = { Surface(plain: $0) }
        let (view, plugin) = try show("Rect()"), surface = try XCTUnwrap(view.surface as? Surface)
        plugin.log = []
        for (kind, x) in [(LoomEventKind.moved, 5.0), (.moved, 30), (.moved, 40), (.moved, 150), (.moved, 30), (.exited, 30)] { _ = window.send(event(kind, CGFloat(x))) }
        XCTAssertEqual(plugin.log, ["move 20,40", "move 30,40", "gone", "move 20,40", "gone"])
        XCTAssertEqual(surface.heard, [])
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: try LoomCompiler.compile("Rect()"))
        plugin.log = []
        _ = window.send(event(.moved))
        XCTAssertEqual(plugin.log, [])
    }

    func testAPluginTakesAKeyBeforeTheDocument() throws {
        let (view, plugin) = try show("state keys = []\non key(code) { keys = keys + [code] }\non keyUp(code) { keys = keys + [code + \" up\"] }\nRect()")
        func press() -> [String] {
            view.routeGameKey(event(.keyDown, key: 123), down: true)
            view.routeGameKey(event(.keyUp, key: 123), down: false)
            return view.runtime.value(of: "keys")?.asList?.map(\.text) ?? []
        }
        XCTAssertEqual(press(), [])
        plugin.takes = false
        XCTAssertEqual(press(), ["left", "left up"])
        XCTAssertEqual(plugin.log.suffix(4), ["down left", "up left", "down left", "up left"])
    }
#endif
}
