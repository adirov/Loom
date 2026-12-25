#if LOOM_PORTABLE
import Foundation
import LoomCompiler
@testable import LoomCore
@testable import LoomNavigation
@_spi(LoomDesktop) @testable import LoomUI
import XCTest

final class PortablePresentationHostTests: XCTestCase {
    private final class Box: LoomHostedControl {}

    private final class Player: LoomHostProvider, LoomNativePlaybackControl {
        var playsInBackgroundWindow = false
        var clipsToScrollViewport = false
        var changes: [Bool] = []
        let nativeHost: LoomHost = LoomHostView(frame: .zero)
        func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
        func setPlayable(_ playable: Bool) { changes.append(playable) }
    }

    private static let scene = """
    state left = 50
    state wide = 200
    state shown = true
    state names = ["content"]
    state opacity = 1
    ZStack(alignment: .topLeading) {
        Media("under").frame(width: 300, height: 200).id("under")
        ZStack(alignment: .topLeading) {
            if shown {
                ZStack(alignment: .topLeading) {
                    for n in names key n { Media(n).frame(width: 100, height: 60).margin(leading: 20, top: 30).id(n) }
                    Rect().background("#ff0000").frame(width: 40, height: 20).margin(leading: 10, top: 5).onTap { emit("tap") }.aboveNatives().id("button")
                }.frame(width: wide, height: 120).background("#ffffff").margin(leading: left, top: 40).id("container")
            }
        }.offset(x: 3, y: 4).opacity(opacity).id("around")
    }.frame(width: 300, height: 200, alignment: .topLeading)
    """

    private let window = LoomViewWindow(size: CGSize(width: 400, height: 400))
    private var controls: [String: Box] = [:]
    private var time = 0.0

    override func setUp() {
        time = max(LoomHostClock.now, LoomHostMotion.latest)
        LoomHostMotion.now = { [unowned self] in time }
    }

    override func tearDown() { LoomHostMotion.now = { LoomHostClock.now } }

    private func view(_ source: String = scene, _ frame: CGRect = CGRect(x: 10, y: 20, width: 300, height: 200)) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile(source), frame: frame, media: { [unowned self] element, _ in
            let box = Box(LoomHostView(frame: .zero), opacity: true)
            controls[element.style.image] = box
            return box
        }, trust: .app)
        window.root.addSubview(view)
        view.updateNow()
        return view
    }

    private func element(_ id: String, _ view: LoomView) throws -> Element { try XCTUnwrap(view.element(id: id), id) }

    private func overlay(_ frame: CGRect) -> LoomPresentationHost {
        let host = LoomPresentationHost(frame: frame)
        window.root.addSubview(host)
        return host
    }

    private func native(_ name: String) throws -> LoomHostView { try XCTUnwrap(controls[name]?.mountHost.hostView, name) }

    private func names(in host: LoomHostView) -> [String] {
        host.subviews.compactMap { view in controls.first { $0.value.mountHost === view }?.key }
    }

    func testThePresentedElementKeepsItsPlaceAndItsHostedViewMovesToTheHostAndBack() throws {
        let view = try view(), container = try element("container", view), content = try native("content"), around = content.superview
        XCTAssertTrue(around === view)
        XCTAssertEqual(content.frame, CGRect(x: 73, y: 74, width: 100, height: 60))
        XCTAssertNil(view.unprojectedFrame(of: container))
        let host = overlay(CGRect(x: 0, y: 300, width: 200, height: 120))
        view.setPresentationHosts([(container, host)])
        XCTAssertTrue(try element("container", view) === container)
        XCTAssertTrue(content.superview === host)
        XCTAssertTrue(controls["content"]?.mountHost === content)
        XCTAssertEqual(content.frame, CGRect(x: 20, y: 30, width: 100, height: 60))
        XCTAssertTrue(try native("under").superview === view)
        XCTAssertEqual(view.layoutFrame(of: container), CGRect(x: 50, y: 40, width: 200, height: 120))
        XCTAssertEqual(view.unprojectedFrame(of: container), CGRect(x: 53, y: 44, width: 200, height: 120))
        XCTAssertNil(view.unprojectedFrame(of: try element("content", view)))
        XCTAssertTrue(view.isLifted(container))
        XCTAssertEqual(view.presentedElements.map(ObjectIdentifier.init), [ObjectIdentifier(container)])
        XCTAssertEqual(view.rect(of: try element("content", view)), CGRect(x: 10, y: 310, width: 100, height: 60))
        view.setPresentationHosts([])
        XCTAssertTrue(content.superview === view)
        XCTAssertEqual(content.frame, CGRect(x: 73, y: 74, width: 100, height: 60))
        XCTAssertNil(view.unprojectedFrame(of: container))
        XCTAssertFalse(view.isLifted(container))
        XCTAssertTrue(view.presentedElements.isEmpty)
        XCTAssertTrue(host.subviews.isEmpty)
    }

    func testTheUnprojectedFrameFollowsTheLayoutWhileTheHostStays() throws {
        let view = try view(), container = try element("container", view), host = overlay(CGRect(x: 0, y: 200, width: 200, height: 120))
        view.setPresentationHosts([(container, host)])
        view.runtime.set("left", .double(80))
        view.runtime.set("wide", .double(150))
        view.updateNow()
        XCTAssertEqual(view.unprojectedFrame(of: container), CGRect(x: 83, y: 44, width: 150, height: 120))
        XCTAssertEqual(host.frame, CGRect(x: 0, y: 200, width: 200, height: 120))
        XCTAssertEqual(try native("content").frame, CGRect(x: 20, y: 30, width: 100, height: 60))
        view.runtime.set("shown", .bool(false))
        view.updateNow()
        XCTAssertNil(view.unprojectedFrame(of: container))
        XCTAssertNil(host.presented)
        XCTAssertTrue(names(in: host).isEmpty)
    }

    func testAHostThatFollowsItsElementMovesWithTheLayoutAndAnimatesOnlyAnAnimatedFlush() throws {
        let view = try view(), container = try element("container", view), host = LoomPresentationHost(frame: .zero)
        view.addSubview(host)
        view.setPresentationHosts([(container, host)])
        XCTAssertEqual(host.frame, .zero)
        host.followsElementFrame = true
        view.runtime.set("left", .double(60))
        view.updateNow()
        XCTAssertEqual(host.frame, CGRect(x: 60, y: 40, width: 200, height: 120))
        XCTAssertFalse(host.isSliding)
        view.runtime.set("left", .double(80))
        view.runtime.set("wide", .double(150))
        view.runtime.animateNextFlush(0.2, curve: LoomCurve(kind: .timing("linear"), duration: 0.2, delay: 0))
        view.updateNow()
        XCTAssertEqual(host.frame, CGRect(x: 80, y: 40, width: 150, height: 120))
        XCTAssertTrue(host.isSliding)
        XCTAssertEqual(host.shownFrame.minX, 60, accuracy: 0.01)
        time += 0.1
        LoomHostMotion.advance(to: time)
        XCTAssertEqual(host.shownFrame.minX, 70, accuracy: 0.01)
        window.root.addSubview(host)
        view.runtime.set("left", .double(10))
        view.updateNow()
        XCTAssertEqual(host.frame, CGRect(x: 80, y: 40, width: 150, height: 120))
        time += 0.2
        LoomHostMotion.advance(to: time)
        XCTAssertFalse(host.isSliding)
    }

    func testClicksReachTheForegroundThroughTheHostThenTheHostedViewsAndThenWhatIsBelow() throws {
        let view = try view(), container = try element("container", view), content = try native("content"), below = LoomHostView(frame: window.root.bounds)
        window.root.addSubview(below)
        let host = overlay(CGRect(x: 60, y: 60, width: 200, height: 120))
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 75, y: 70)) === below)
        view.setPresentationHosts([(container, host)])
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 75, y: 70)) === view)
        XCTAssertTrue(host.takesForeground(at: CGPoint(x: 75, y: 70)))
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 150, y: 120)) === content)
        XCTAssertFalse(host.takesForeground(at: CGPoint(x: 150, y: 120)))
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 250, y: 170)) === below)
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 20, y: 30)) === below)
        host.isHidden = true
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 75, y: 70)) === below)
        host.isHidden = false
        view.setPresentationHosts([])
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 75, y: 70)) === below)
    }

    func testAHostInsideItsViewKeepsItsHostedViewsOverTheForegroundOfTheDocument() throws {
        let view = try view(), container = try element("container", view), content = try native("content")
        let host = LoomPresentationHost(frame: CGRect(x: 40, y: 15, width: 200, height: 120))
        view.addSubview(host)
        view.setPresentationHosts([(container, host)])
        XCTAssertTrue(LoomStillPoses.foregroundHit(view.runtime.root, CGPoint(x: 70, y: 50)))
        XCTAssertTrue(view.hitTest(CGPoint(x: 80, y: 70)) === content)
        XCTAssertTrue(view.hitTest(CGPoint(x: 65, y: 45)) === view)
    }

    func testAReleasedHostGivesItsHostedViewsBack() throws {
        let view = try view(), container = try element("container", view), content = try native("content")
        weak var released: LoomPresentationHost?
        autoreleasepool {
            let host = overlay(CGRect(x: 0, y: 200, width: 200, height: 120))
            released = host
            view.setPresentationHosts([(container, host)])
            XCTAssertTrue(content.superview === host)
            host.removeFromSuperview()
        }
        XCTAssertNil(released)
        XCTAssertNil(view.unprojectedFrame(of: container))
        XCTAssertTrue(view.presentedElements.isEmpty)
        XCTAssertTrue(view.hasPendingUpdate)
        view.updateIfPending()
        XCTAssertTrue(content.superview === view)
        XCTAssertEqual(content.frame, CGRect(x: 73, y: 74, width: 100, height: 60))
    }

    func testReplacedRoutesMoveTheHostedViewsFromHostToHostAndSeveralHostsWorkAtOnce() throws {
        let source = """
        VStack(alignment: .leading, spacing: 0) {
            for n in ["a", "b", "c"] key n { ZStack(alignment: .topLeading) { Media(n).frame(width: 20, height: 10).margin(leading: 5) }.frame(width: 100, height: 40, alignment: .topLeading).id("row" + n) }
        }
        """
        let view = try view(source, CGRect(x: 10, y: 20, width: 100, height: 120)), rows = try ["rowa", "rowb", "rowc"].map { try element($0, view) }
        let first = overlay(CGRect(x: 0, y: 300, width: 100, height: 40)), second = overlay(CGRect(x: 200, y: 300, width: 100, height: 40))
        view.setPresentationHosts([(rows[0], first), (rows[1], second)])
        XCTAssertEqual([names(in: first), names(in: second), names(in: view)], [["a"], ["b"], ["c"]])
        XCTAssertEqual(try native("b").frame, CGRect(x: 5, y: 0, width: 20, height: 10))
        XCTAssertEqual(view.unprojectedFrame(of: rows[1]), CGRect(x: 0, y: 40, width: 100, height: 40))
        view.setPresentationHosts([(rows[1], first), (rows[2], second)])
        XCTAssertEqual([names(in: first), names(in: second), names(in: view)], [["b"], ["c"], ["a"]])
        XCTAssertEqual(try native("a").frame, CGRect(x: 5, y: 0, width: 20, height: 10))
        XCTAssertNil(view.unprojectedFrame(of: rows[0]))
        XCTAssertTrue(first.presented?.element === rows[1])
    }

    func testAnElementInsideAPresentedOneStaysWithIt() throws {
        let view = try view(), container = try element("container", view), content = try element("content", view)
        let host = overlay(CGRect(x: 0, y: 200, width: 200, height: 120)), inner = overlay(CGRect(x: 0, y: 330, width: 100, height: 60))
        view.setPresentationHosts([(container, host), (content, inner)])
        XCTAssertTrue(try native("content").superview === host)
        XCTAssertNil(view.unprojectedFrame(of: content))
        XCTAssertNil(inner.presented)
    }

    func testHostedViewsStandInPaintOrderInTheHostAndAForeignOneKeepsItsPlace() throws {
        let view = try view(), container = try element("container", view), host = overlay(CGRect(x: 0, y: 200, width: 200, height: 120)), foreign = LoomHostView(frame: .zero)
        host.addSubview(foreign)
        view.setPresentationHosts([(container, host)])
        view.runtime.set("names", .list(["header", "content", "footer"].map(Value.string)))
        view.updateNow()
        XCTAssertEqual(names(in: host), ["header", "content", "footer"])
        XCTAssertTrue(host.subviews.first === foreign)
        view.runtime.set("names", .list(["footer", "content"].map(Value.string)))
        view.updateNow()
        XCTAssertEqual(names(in: host), ["footer", "content"])
        XCTAssertTrue(host.subviews.first === foreign)
    }

    func testAMovedHostedViewKeepsTheFocusAndItsWindow() throws {
        let view = try view(), container = try element("container", view), content = try native("content"), host = overlay(CGRect(x: 0, y: 200, width: 200, height: 120))
        var focuses = 0
        XCTAssertTrue(window.makeFirstResponder(content))
        window.onFocusChange = { _ in focuses += 1 }
        view.setPresentationHosts([(container, host)])
        XCTAssertTrue(content.window === window)
        XCTAssertTrue(window.firstResponder === content)
        view.setPresentationHosts([])
        XCTAssertTrue(window.firstResponder === content)
        XCTAssertEqual(focuses, 0)
    }

    func testTheOpacityAndTheClipsAroundThePresentedElementStayBehind() throws {
        let source = """
        state opacity = 0.5
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                ZStack(alignment: .topLeading) { Media("content").frame(width: 200, height: 60).id("content") }.frame(width: 100, height: 60, alignment: .topLeading).id("container")
            }.frame(width: 50, height: 30, alignment: .topLeading).clip().opacity(opacity)
        }.fillWidth().fillHeight()
        """
        let view = try view(source), container = try element("container", view), content = try native("content"), host = overlay(CGRect(x: 0, y: 200, width: 100, height: 60))
        let clipped = view.viewport(of: try element("content", view), inStrips: true)
        XCTAssertEqual(clipped, CGRect(x: 0, y: 0, width: 50, height: 30))
        XCTAssertEqual(content.alphaValue, 0.5, accuracy: 0.001)
        view.setPresentationHosts([(container, host)])
        XCTAssertNil(view.viewport(of: try element("content", view), inStrips: true))
        XCTAssertEqual(view.hostedPath(of: try element("content", view)).map(\.style.id), ["content", "container"])
        XCTAssertEqual(content.frame, CGRect(x: 0, y: 0, width: 200, height: 60))
        XCTAssertEqual(content.alphaValue, 1, accuracy: 0.001)
        view.setPresentationHosts([])
        XCTAssertEqual(content.alphaValue, 0.5, accuracy: 0.001)
    }

    func testAScrolledRowStaysInItsHostWhileItsOldPlaceScrollsAway() throws {
        let source = """
        ScrollView { VStack(alignment: .leading, spacing: 0) { for i in range(0, 10) key i { ZStack(alignment: .topLeading) { Media("m" + str(i)).frame(width: 20, height: 10).margin(leading: 5, top: 3) }.frame(width: 100, height: 40, alignment: .topLeading).id("row" + str(i)) } } }.frame(width: 100, height: 100).id("list")
        """
        let view = try view(source, CGRect(x: 0, y: 0, width: 100, height: 100)), row = try element("row1", view), list = try element("list", view), content = try native("m1"), host = overlay(CGRect(x: 200, y: 200, width: 100, height: 40))
        view.setPresentationHosts([(row, host)])
        XCTAssertEqual(view.unprojectedFrame(of: row), CGRect(x: 0, y: 40, width: 100, height: 40))
        list.scrollOffset.y = 60
        view.followScrolling()
        XCTAssertEqual(view.unprojectedFrame(of: row), CGRect(x: 0, y: -20, width: 100, height: 40))
        XCTAssertEqual(content.frame, CGRect(x: 5, y: 3, width: 20, height: 10))
        XCTAssertNil(content.viewport)
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 210, y: 208)) === content)
        XCTAssertEqual(try native("m3").frame, CGRect(x: 5, y: 63, width: 20, height: 10))
        view.setPresentationHosts([])
        XCTAssertTrue(content.superview === view)
        XCTAssertEqual(content.frame, CGRect(x: 5, y: -17, width: 20, height: 10))
        XCTAssertNotNil(content.viewport)
    }

    func testAPlayerPlaysWhereItsHostIsShown() throws {
        let player = Player()
        let source = "ZStack(alignment: .topLeading) { ZStack { Media(\"clip\").frame(width: 40, height: 40) }.frame(width: 40, height: 40).margin(top: 500).id(\"row\") }.frame(width: 100, height: 100, alignment: .topLeading)"
        let view = LoomView(document: try LoomCompiler.compile(source), frame: CGRect(x: 0, y: 0, width: 100, height: 100), media: { _, _ in player }, trust: .app)
        window.root.addSubview(view)
        view.updateNow()
        XCTAssertNotEqual(player.changes.last, true)
        let host = overlay(CGRect(x: 0, y: 200, width: 40, height: 40))
        view.setPresentationHosts([(try element("row", view), host)])
        XCTAssertEqual(player.changes.last, true)
        host.isHidden = true
        view.updateNow()
        XCTAssertEqual(player.changes.last, false)
    }

    func testARowThatIsRecycledIsNoLongerPresented() throws {
        let source = """
        state rows = 100
        ScrollView { List(spacing: 0) { for i in range(0, rows) key i { Rect().frame(width: 100, height: 40).id("row" + str(i)) } } }.frame(width: 100, height: 100)
        """
        let view = LoomView(document: try LoomCompiler.compile(source), frame: CGRect(x: 0, y: 0, width: 100, height: 100), trust: .app), host = overlay(CGRect(x: 0, y: 200, width: 100, height: 40))
        window.root.addSubview(view)
        view.updateNow()
        let row = try element("row1", view)
        view.setPresentationHosts([(row, host)])
        XCTAssertEqual(view.unprojectedFrame(of: row), CGRect(x: 0, y: 40, width: 100, height: 40))
        view.runtime.set("rows", .int(1))
        view.updateNow()
        XCTAssertNil(view.unprojectedFrame(of: row))
        XCTAssertNil(host.presented)
    }
}
#endif
