@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import LoomNavigation
@_spi(LoomDesktop) import LoomUI
import XCTest

final class PresentedWindowsTests: XCTestCase {
    private final class Pane: LoomHostView, PlacedPane {
        var placed: () -> Void = {}
        func place(_ frame: CGRect, clip: CGRect, in window: UInt32) { placed() }
        func unplace() {}
        func takeFocus(step: Int32) {}
    }

    private final class Window: LoomPresentedWindow {
        var seen: [String] = []
        override func shownChanged(_ shown: Bool) { seen.append(shown ? "shown" : "hidden") }
        override func fullScreenChanged(_ full: Bool) { seen.append("full \(full)") }
        override func willClose() { seen.append("closing") }
    }

    private let main = Window(size: CGSize(width: 300, height: 200))
    private var asked: [(UInt32, Bool?)] = []
    private let turn = Desktop.turnFullScreen, place = Desktop.placeWindow, retitle = Desktop.retitle, shield = Desktop.shield, signal = Desktop.signal, isWindowActive = Screen.isWindowActive
    private let presenter = PresentedWindows.shared
    private let hooks = (Desktop.stayOnTop, Desktop.limit, Desktop.reframeWindow, Desktop.move, Desktop.drag, Desktop.onHold, DesktopStage.frameInset)

    override func setUpWithError() throws {
        DesktopStage.install(presenter: PresentedWindows.shared)
        prepareDesktopText()
        Desktop.retitle = { _ in }
        Desktop.turnFullScreen = { [weak self] in self?.asked.append((Desktop.window.id, $0)) }
        main.name = "Main"
        main.makeKeyAndOrderFront(nil)
        let stage = try DesktopStage(main, title: "Main")
        stage.show()
        presenter.start(with: stage)
        frame(300, 200, 1, 1)
    }

    override func tearDown() {
        presenter.end()
        for id in Desktop.windows.keys where id != 0 { Desktop.windows[id] = nil }
        Desktop.window = Desktop.main
        Desktop.endDocuments()
        (Desktop.main.place, Desktop.main.workArea) = (nil, .zero)
        (Desktop.turnFullScreen, Desktop.placeWindow, Desktop.retitle, Desktop.shield, Desktop.signal, Screen.isWindowActive, LoomPresentedWindow.presenter) = (turn, place, retitle, shield, signal, isWindowActive, nil)
        (Desktop.stayOnTop, Desktop.limit, Desktop.reframeWindow, Desktop.move, Desktop.drag, Desktop.onHold, DesktopStage.frameInset) = hooks
    }

    private func window(_ source: String = #"Button("Add") { emit("add") }.id("add").frame(width: 100, height: 40)"#, onAdd: @escaping () -> Void = {}) throws -> Window {
        let window = Window(size: CGSize(width: 100, height: 40))
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: window.root.bounds, trust: .app)
        view.onEmit = { _, _ in onAdd() }
        window.fill(with: view)
        return window
    }

    private func show(_ window: Window) throws -> HostWindow {
        window.makeKeyAndOrderFront(nil)
        return try XCTUnwrap(presenter.host(of: window))
    }

    private func shownWindow(drawFrame: Bool = false) throws -> (Window, HostWindow) {
        let window = try window(), host = try show(window)
        if drawFrame { draw(host) }
        return (window, host)
    }

    private func draw(_ host: HostWindow, _ width: Float = 100, _ height: Float = 40) { host.perform { frame(width, height, 1, 1) } }
    private func click(_ host: HostWindow) {
        host.perform { for kind: UInt32 in 0 ... 2 { mouse(kind, 50, 20, 0, 1, 0) } }
        draw(host)
    }

    #if (os(Linux) || os(Windows)) && LOOM_PLATFORM_SERVICES
    func testAPageOffersItsKeysToTheWindowItIsIn() throws {
        let window = Window(size: CGSize(width: 100, height: 40)), pane = WebPane()
        pane.frame = window.root.bounds
        window.root.addSubview(pane)
        var heard: [String] = [], taken = true
        for (name, window) in [("main", main), ("beside", window)] {
            for (key, modifiers) in [(UInt16(53), nil), (5, .command)] as [(UInt16, LoomModifierFlags?)] {
                window.router.setKey(key, with: self, priority: .modal, modifiers: modifiers) { event in
                    heard.append("\(name) \(event.keyCode) \(event.isARepeat)")
                    return taken ? .invoked : .rejected
                }
            }
        }
        draw(try show(window))
        window.makeFirstResponder(pane)
        XCTAssertTrue(pane.pageOffersKey("escape", modifiers: 32))
        XCTAssertTrue(pane.pageOffersKey("g", modifiers: 18))
        XCTAssertFalse(pane.pageOffersKey("f", modifiers: 18))
        taken = false
        XCTAssertFalse(pane.pageOffersKey("escape", modifiers: 0))
        XCTAssertEqual(heard, ["beside 53 true", "beside 5 false", "beside 53 false"])
        XCTAssertTrue(window.focusTarget === pane)
        XCTAssertTrue(Desktop.window === Desktop.main)
    }
    #endif

    func testAWindowOfTheAppOpensBesideTheMainOne() throws {
        var added = 0
        let window = try window { added += 1 }
        XCTAssertNil(presenter.host(of: window))
        let host = try show(window)
        XCTAssertNotEqual(host.id, 0)
        XCTAssertTrue(Desktop.windows[host.id] === host)
        draw(host)
        click(host)
        XCTAssertEqual(added, 1)
        click(Desktop.main)
        XCTAssertEqual(added, 1)
        XCTAssertTrue(Desktop.window === Desktop.main)
    }

    func testAShownWindowOpensOnce() throws {
        let window = try window()
        window.orderFront(nil)
        let host = presenter.host(of: window), count = Desktop.windows.count
        window.makeKeyAndOrderFront(nil)
        window.orderFrontRegardless()
        XCTAssertTrue(presenter.host(of: window) === host)
        XCTAssertEqual(Desktop.windows.count, count)
    }

    func testAHiddenWindowLeavesAndComesBack() throws {
        let (window, first) = try shownWindow(drawFrame: true)
        window.orderOut(nil)
        XCTAssertNil(presenter.host(of: window))
        XCTAssertNil(first.stage)
        let second = try show(window)
        XCTAssertFalse(second === first)
        XCTAssertEqual(second.presented, window)
    }

    func testAWindowShownBeforeTheProgramRunsOpensWithIt() throws {
        let stage = try XCTUnwrap(Desktop.main.stage), window = try window()
        presenter.end()
        window.orderFront(nil)
        XCTAssertNil(presenter.host(of: window))
        presenter.start(with: stage)
        XCTAssertNotNil(presenter.host(of: window))
        XCTAssertEqual(Desktop.windows.count, 2)
    }

    func testTheUserClosesAWindowOnlyIfItAgrees() throws {
        let (window, host) = try shownWindow()
        window.closeInterceptor = { true }
        XCTAssertFalse(presenter.allowsClosing(host))
        XCTAssertNotNil(presenter.host(of: window))
        window.closeInterceptor = nil
        XCTAssertTrue(presenter.allowsClosing(host))
        XCTAssertEqual(window.seen, ["shown", "closing", "hidden"])
        XCTAssertNil(presenter.host(of: window))
        XCTAssertTrue(presenter.allowsClosing(host))
        XCTAssertEqual(window.seen, ["shown", "closing", "hidden"])
    }

    func testAWindowThatAsksTheUserStaysUntilTheAnswer() throws {
        let (window, host) = try shownWindow()
        window.closeInterceptor = { true }
        XCTAssertFalse(presenter.allowsClosing(host))
        XCTAssertFalse(presenter.allowsClosing(host))
        XCTAssertEqual(window.seen, ["shown"])
        window.closeInterceptor = nil
        XCTAssertFalse(presenter.hidesInTray(main), "there is no icon to come back from")
        window.closeOrHide()
        XCTAssertEqual(window.seen, ["shown", "closing", "hidden"])
        XCTAssertNil(presenter.host(of: window))
        XCTAssertNil(host.stage)
        XCTAssertFalse(window.isKeyWindow)
    }

    func testANewTitleReachesTheOpenWindow() throws {
        var titles: [(UInt32, String)] = []
        let window = try window()
        window.title = "First"
        let host = try show(window)
        Desktop.retitle = { titles.append((Desktop.window.id, $0)) }
        window.title = "Early"
        titles = []
        draw(host)
        XCTAssertEqual(titles.map(\.0), [host.id])
        XCTAssertEqual(titles.map(\.1), ["Early"])
        window.title = "Later"
        XCTAssertEqual(titles.map(\.0), [host.id, host.id])
        XCTAssertEqual(titles.last?.1, "Later")
    }

    func testAWindowThatTheSystemClosesHearsItOnce() throws {
        let (window, host) = try shownWindow()
        closeBySystem(host)
        host.wasClosed?()
        XCTAssertEqual(window.seen, ["shown", "closing", "hidden"])
        XCTAssertFalse(window.isVisible)
        XCTAssertNil(presenter.host(of: window))
    }

    func testAWindowMayCloseItselfInItsOwnClick() throws {
        var shown: Window?
        let window = try window { shown?.close() }
        shown = window
        let host = try show(window)
        draw(host)
        click(host)
        XCTAssertEqual(window.seen, ["shown", "closing", "hidden"])
        XCTAssertNil(host.stage)
        click(Desktop.main)
    }

    func testAClosedWindowIsReleased() throws {
        weak var released: Window?
        try {
            let window = try window()
            released = window
            draw(try show(window))
        }()
        XCTAssertNotNil(released)
        released?.close()
        Desktop.windows = Desktop.windows.filter { $0.key == 0 }
        XCTAssertNil(released)
    }

    func testAProtectedWindowIsProtectedAgainInItsNextFirstFrame() throws {
        let window = try window(), other = try self.window(), area = CGRect(x: 0, y: 0, width: 10, height: 10)
        func isShielded(_ window: Window) throws -> Bool {
            let host = try XCTUnwrap(presenter.host(of: window))
            draw(host)
            return try XCTUnwrap(host.screen).showsGuarded
        }
        XCTAssertFalse(window.setCaptureExclusion(area))
        other.makeKeyAndOrderFront(nil)
        for _ in 0 ..< 2 {
            window.makeKeyAndOrderFront(nil)
            XCTAssertTrue(try isShielded(window))
            XCTAssertFalse(try isShielded(other))
            window.orderOut(nil)
        }
        XCTAssertTrue(window.setCaptureExclusion(nil))
        window.makeKeyAndOrderFront(nil)
        XCTAssertFalse(try isShielded(window))
        window.setCaptureExclusion(area)
        XCTAssertTrue(try isShielded(window))
        window.setCaptureExclusion(nil)
        XCTAssertFalse(try isShielded(window))
    }

    private func shields() -> () -> [String] {
        var asked: [String] = []
        Desktop.shield = { asked.append("\(Desktop.window.id) \($0)") }
        return {
            defer { asked = [] }
            return asked
        }
    }

    func testAProtectionIsAskedForWithoutWaitingForAFrame() {
        let asked = shields()
        var signals = 0
        Desktop.signal = { signals += 1 }
        main.setCaptureExclusion(CGRect(x: 0, y: 0, width: 10, height: 10))
        XCTAssertEqual(asked(), ["0 true"])
        XCTAssertEqual(signals, 1)
    }

    func testAWindowThatIsNotOpenYetIsProtectedByItsFirstFrameAndNoOtherWindowIs() throws {
        let window = try window(), asked = shields()
        let host = try show(window)
        window.setCaptureExclusion(CGRect(x: 0, y: 0, width: 10, height: 10))
        XCTAssertEqual(asked(), [])
        draw(host)
        XCTAssertEqual(asked(), ["\(host.id) true"])
        draw(Desktop.main, 300, 200)
        XCTAssertEqual(asked(), ["0 false"])
    }

    func testAProtectionIsLiftedOnlyByAFrameAndNotAfterALaterRequest() {
        let area = CGRect(x: 0, y: 0, width: 10, height: 10), asked = shields()
        for draws in [false, true] {
            main.setCaptureExclusion(area)
            XCTAssertEqual(asked(), ["0 true"])
            if draws { draw(Desktop.main, 300, 200) }
            main.setCaptureExclusion(nil)
            main.setCaptureExclusion(area)
            draw(Desktop.main, 300, 200)
            XCTAssertFalse(asked().contains("0 false"))
            main.setCaptureExclusion(nil)
            XCTAssertEqual(asked(), [])
            draw(Desktop.main, 300, 200)
            XCTAssertEqual(asked(), ["0 false"])
        }
    }

    func testAProtectionAskedForWhileAFrameIsDrawnHoldsAfterIt() {
        let pane = Pane(frame: CGRect(x: 0, y: 0, width: 50, height: 50)), asked = shields()
        pane.placed = { [main] in main.setCaptureExclusion(CGRect(x: 0, y: 0, width: 10, height: 10)) }
        main.root.addSubview(pane)
        draw(Desktop.main, 300, 200)
        XCTAssertEqual(asked(), ["0 true", "0 true"])
    }

    func testAWindowProtectedBeforeTheProgramRunsOpensProtected() throws {
        let stage = try XCTUnwrap(Desktop.main.stage), window = try window()
        presenter.end()
        window.setCaptureExclusion(CGRect(x: 0, y: 0, width: 10, height: 10))
        window.orderFront(nil)
        presenter.start(with: stage)
        let host = try XCTUnwrap(presenter.host(of: window))
        draw(host)
        XCTAssertTrue(try XCTUnwrap(host.screen).showsGuarded)
    }

    #if LOOM_CAPTURE
    func testAPictureKeepsTheMainWindowWhileAnotherIsAskedFor() throws {
        Desktop.followWindows()
        let window = try window()
        window.makeKeyAndOrderFront(nil)
        for _ in 0 ..< 2 {
            _ = try captureData(CGSize(width: 300, height: 200))
            XCTAssertTrue(Desktop.main.stage?.window === main)
        }
        XCTAssertEqual(main.seen, ["shown"])
    }
    #endif

    func testAWindowKeepsItsStateWhileItIsHidden() throws {
        var titles: [String] = [], places: [WindowPlace] = []
        let window = try window(), field = LoomHostView(frame: .zero)
        Desktop.retitle = { titles.append($0) }
        (Desktop.placeWindow, Desktop.reframeWindow) = ({ places.append(WindowPlace($1)) }, { places.append(WindowPlace($1)) })
        window.makeKeyAndOrderFront(nil)
        weak var first = presenter.host(of: window)?.stage
        window.makeFirstResponder(field)
        window.orderOut(nil)
        XCTAssertNil(first)
        window.title = "Hidden"
        window.toggleFullScreen(nil)
        titles = []
        let host = try show(window)
        draw(host)
        XCTAssertEqual(titles, ["Hidden"])
        XCTAssertEqual(places, [WindowPlace(frame: .zero), WindowPlace(frame: .zero, state: .fullScreen)])
        host.moved(to: WindowPlace(frame: window.frame))
        XCTAssertTrue(window.isShownFullScreen)
        XCTAssertTrue(window.focusTarget === field)
        XCTAssertTrue(window.isKeyWindow)
    }

    func testTheMainWindowComesBackWhileAnotherIsOpen() throws {
        let window = try window()
        window.makeKeyAndOrderFront(nil)
        Desktop.main.ended()
        Desktop.main.wasClosed?()
        XCTAssertFalse(main.isVisible)
        let host = try show(main)
        XCTAssertNotEqual(host.id, 0)
        draw(host, 300, 200)
        XCTAssertTrue(main.isKeyWindow)
        XCTAssertFalse(window.isKeyWindow)
    }

    func testPopUpsLeaveWithTheMainWindowAndWindowsStay() throws {
        let popup = try window(), document = try window()
        popup._canBecomeKey = false
        popup.orderFront(nil)
        document.makeKeyAndOrderFront(nil)
        Desktop.main.wasClosed?()
        XCTAssertEqual(main.seen, ["shown", "closing", "hidden"])
        XCTAssertNil(presenter.host(of: popup))
        XCTAssertFalse(popup.isVisible)
        XCTAssertNotNil(presenter.host(of: document))
    }

    private func popUp() throws -> Window {
        let popUp = try window()
        popUp._canBecomeKey = false
        popUp.orderFront(nil)
        presenter.settle()
        return popUp
    }

    private func hideMainWithoutAskingTheHost() {
        Desktop.windows[0] = nil
        main.orderOut(nil)
        Desktop.windows[0] = Desktop.main
    }

    private func closeBySystem(_ host: HostWindow) {
        if host !== Desktop.main { loom_host_close_window(host.id) }
        host.ended()
        host.wasClosed?()
    }

    func testAPopUpLeavesWithTheWindowItOpenedIn() throws {
        let document = try window(), first = try popUp()
        document.makeKeyAndOrderFront(nil)
        let second = try popUp()
        closeBySystem(Desktop.main)
        XCTAssertNil(presenter.host(of: first))
        XCTAssertNotNil(presenter.host(of: second))
        closeBySystem(try XCTUnwrap(presenter.host(of: document)))
        XCTAssertNil(presenter.host(of: second))
        XCTAssertEqual(second.seen, ["shown", "closing", "hidden"])
    }

    func testAPopUpLeavesWhenItsWindowIsHiddenAndTakesTheKeysNoMore() throws {
        let document = try window()
        document.makeKeyAndOrderFront(nil)
        let popUp = try popUp()
        popUp._canBecomeKey = true
        popUp.makeKeyAndOrderFront(nil)
        document.orderOut(nil)
        presenter.settle()
        XCTAssertNil(presenter.host(of: popUp))
        XCTAssertFalse(popUp.isKeyWindow)
        XCTAssertNotNil(presenter.host(of: main))
    }

    func testAPopUpLeavesWithTheMainWindowThatCameBack() throws {
        let popUp = try popUp()
        hideMainWithoutAskingTheHost()
        main.makeKeyAndOrderFront(nil)
        presenter.settle()
        closeBySystem(Desktop.main)
        XCTAssertNotNil(presenter.host(of: popUp))
        closeBySystem(try XCTUnwrap(presenter.host(of: main)))
        XCTAssertNil(presenter.host(of: popUp))
    }

    func testAPopUpStaysWhileAPlainMainWindowIsOpen() throws {
        presenter.end()
        let plain = LoomViewWindow(size: CGSize(width: 300, height: 200)), stage = try DesktopStage(plain, title: "Main")
        stage.show()
        presenter.start(with: stage)
        draw(Desktop.main, 300, 200)
        let popUp = try popUp()
        XCTAssertNotNil(presenter.host(of: popUp))
        popUp._canBecomeKey = true
        popUp.makeKeyAndOrderFront(nil)
        draw(Desktop.main, 300, 200)
        XCTAssertTrue(popUp.isKeyWindow)
        XCTAssertFalse(plain.isKeyWindow)
        XCTAssertTrue(presenter.allowsClosing(Desktop.main))
        closeBySystem(Desktop.main)
        XCTAssertNil(presenter.host(of: popUp))
        XCTAssertEqual(popUp.seen.suffix(2), ["closing", "hidden"])
    }

    func testAPopUpDoesNotOpenAloneInTheTurnTheLastWindowLeaves() throws {
        hideMainWithoutAskingTheHost()
        let popUp = try popUp()
        XCTAssertNil(presenter.host(of: popUp))
        XCTAssertFalse(popUp.isVisible)
    }

    func testAPopUpThatTookTheKeysKeepsThemWhileItsWindowDraws() throws {
        Screen.isWindowActive = { Desktop.window === Desktop.main }
        draw(Desktop.main, 300, 200)
        let popUp = try popUp()
        popUp._canBecomeKey = true
        popUp.makeKeyAndOrderFront(nil)
        draw(Desktop.main, 300, 200)
        draw(try XCTUnwrap(presenter.host(of: popUp)))
        XCTAssertTrue(popUp.isKeyWindow)
        XCTAssertFalse(main.isKeyWindow)
        popUp.orderOut(nil)
        draw(Desktop.main, 300, 200)
        XCTAssertTrue(main.isKeyWindow)
        popUp.makeKeyAndOrderFront(nil)
        click(Desktop.main)
        XCTAssertTrue(main.isKeyWindow)
        XCTAssertFalse(popUp.isKeyWindow)
    }

    func testANewWindowDoesNotHearThatItLostTheKeys() throws {
        let window = try window()
        var heard: [Notification.Name] = []
        let tokens = [LoomViewWindow.didBecomeKeyNotification, LoomViewWindow.didResignKeyNotification].map { name in
            NotificationCenter.default.addObserver(forName: name, object: window, queue: nil) { _ in heard.append(name) }
        }
        defer { tokens.forEach(NotificationCenter.default.removeObserver) }
        window.makeKeyAndOrderFront(nil)
        XCTAssertEqual(heard, [])
        XCTAssertTrue(window.isKeyWindow)
        window.orderOut(nil)
        window.makeKeyAndOrderFront(nil)
        XCTAssertEqual(heard, [LoomViewWindow.didResignKeyNotification, LoomViewWindow.didBecomeKeyNotification])
    }

    func testOneWindowHasTheKeys() throws {
        let window = try window(), popup = try self.window()
        popup._canBecomeKey = false
        window.makeKeyAndOrderFront(nil)
        XCTAssertTrue(window.isKeyWindow)
        XCTAssertFalse(main.isKeyWindow)
        popup.makeKeyAndOrderFront(nil)
        XCTAssertFalse(popup.isKeyWindow)
        XCTAssertTrue(window.isKeyWindow)
        click(Desktop.main)
        XCTAssertTrue(main.isKeyWindow)
        XCTAssertFalse(window.isKeyWindow)
    }

    func testTheUserMovesAWindowAndTurnsItFullScreen() throws {
        let (window, host) = try shownWindow(drawFrame: true)
        host.moved(to: WindowPlace(frame: CGRect(x: 30, y: 40, width: 100, height: 40)))
        host.moved(to: WindowPlace(frame: CGRect(x: 30, y: 40, width: 100, height: 40), state: .fullScreen))
        host.moved(to: WindowPlace(frame: CGRect(x: 30, y: 40, width: 100, height: 40)))
        XCTAssertEqual(window.seen, ["shown", "full true", "full false"])
        XCTAssertEqual(window.isFullScreen, false)
    }

    func testThePointerIsFoundFromEveryWindowOnScreensOfDifferentHeight() throws {
        let (window, host) = try shownWindow(drawFrame: true)
        Desktop.main.stands(at: CGPoint(x: 100, y: 50))
        host.stands(at: CGPoint(x: 1920, y: -400))
        Desktop.main.perform { mouse(0, 20, 30, 0, 0, 0) }
        XCTAssertEqual(main.convertPoint(fromScreen: LoomView.input.pointer), CGPoint(x: 20, y: 30))
        XCTAssertEqual(window.convertPoint(fromScreen: LoomView.input.pointer), CGPoint(x: -1800, y: 480))
        host.perform { mouse(0, 5, 6, 0, 0, 0) }
        XCTAssertEqual(window.convertPoint(fromScreen: LoomView.input.pointer), CGPoint(x: 5, y: 6))
        XCTAssertEqual(main.convertPoint(fromScreen: LoomView.input.pointer), CGPoint(x: 1825, y: -444))
    }

    func testAWindowThatFillsItsScreenStandsAtTheCornerItIsSeenAt() throws {
        let (window, host) = try shownWindow(drawFrame: true), normal = CGRect(x: 230, y: 40, width: 100, height: 40)
        for state in [WindowPlace.State.maximized, .fullScreen] {
            host.stands(at: CGPoint(x: 230, y: 40))
            host.moved(to: WindowPlace(frame: normal))
            host.stands(at: CGPoint(x: 200, y: 0))
            host.moved(to: WindowPlace(frame: normal, state: state))
            XCTAssertEqual(window.origin, CGPoint(x: 200, y: 0))
            XCTAssertEqual(host.place?.frame, normal)
            host.moved(to: WindowPlace(frame: normal))
            host.stands(at: CGPoint(x: 230, y: 40))
            XCTAssertEqual(window.origin, CGPoint(x: 230, y: 40))
        }
    }

    func testEveryWindowFollowsTheScaleOfTheApp() throws {
        let chat = try window(), picker = try window(), film = try window(), windows = [main, chat, picker, film]
        var placed: [CGRect] = []
        Desktop.reframeWindow = { placed.append(WindowPlace($1).frame) }
        defer { LoomWindowScale.shared.setPercent(100) }
        Desktop.main.workArea = .zero
        XCTAssertNil(main.visibleScreenFrame)
        (chat.origin, picker._canBecomeKey, film.isBorderless) = (CGPoint(x: 500, y: 400), false, true)
        LoomWindowScale.shared.setPercent(200)
        let screen = CGRect(x: 0, y: 40, width: 1920, height: 1040), half = CGRect(x: 480, y: 300, width: 960, height: 520)
        Desktop.main.workArea = screen
        for window in windows.dropFirst() {
            window.orderFront(nil)
            draw(try XCTUnwrap(presenter.host(of: window)))
        }
        XCTAssertEqual(windows.map { presenter.host(of: $0)?.interfaceScale }, [2, 2, 2, 2])
        XCTAssertEqual(windows.map(\.visibleScreenFrame), [half, half, half, half])
        XCTAssertEqual(placed, [chat, picker, film].map(\.frame))
        LoomWindowScale.shared.setPercent(0)
        presenter.host(of: chat)?.workArea.size = CGSize(width: 2560, height: 1400)
        XCTAssertEqual(windows.map { presenter.host(of: $0)?.interfaceScale }, [1.1, 1.5, 2, 1.1] as [CGFloat?])
    }

    func testTheMainWindowTurnsFullScreenOnce() {
        main.toggleFullScreen(nil)
        XCTAssertEqual(asked.map(\.0), [0])
        XCTAssertEqual(asked.map(\.1), [true])
        Desktop.main.moved(to: WindowPlace(frame: CGRect(x: 5, y: 5, width: 300, height: 200)))
        XCTAssertTrue(main.isShownFullScreen)
        Desktop.main.moved(to: WindowPlace(frame: CGRect(x: 5, y: 5, width: 300, height: 200), state: .fullScreen))
        XCTAssertEqual(main.seen, ["shown", "full true"])
        XCTAssertEqual(main.isFullScreen, true)
    }

    func testAWindowAskedForFullScreenEarlyTurnsWithItsFirstFrame() throws {
        Desktop.main.stage?.turn(fullScreen: false)
        asked = []
        main.toggleFullScreen(nil)
        let stage = try DesktopStage(main, title: "Main")
        stage.show()
        asked = []
        frame(300, 200, 1, 2)
        XCTAssertEqual(asked.map(\.1), [true])
    }

    private final class Places: LoomWindowPresenter {
        var frames: [CGRect] = [], ends = 0
        func present(_ window: LoomPresentedWindow) {}
        func withdraw(_ window: LoomPresentedWindow) {}
        func place(_ window: LoomPresentedWindow, _ frame: CGRect) { frames.append(frame) }
        func setFullScreen(_ window: LoomPresentedWindow, _ full: Bool) {}
    }

    private static let wide = CGSize(width: 16, height: 9)

    private func film(least: CGSize = .zero, most: CGFloat = .infinity, ratio: CGSize = .zero, _ change: (Window) -> Void = { _ in }) throws -> (Window, HostWindow, DesktopStage, Places) {
        let window = Window(size: CGSize(width: 320, height: 180)), places = Places()
        window.origin = CGPoint(x: 40, y: 30)
        (window.limits.minimum, window.limits.maximum, window.limits.aspectRatio) = (least, CGSize(width: most, height: most), ratio)
        change(window)
        LoomPresentedWindow.presenter = presenter
        window.orderFront(nil)
        let host = try XCTUnwrap(presenter.host(of: window))
        draw(host, 320, 180)
        LoomPresentedWindow.presenter = places
        window.onResizeEnd = { places.ends += 1 }
        return (window, host, try XCTUnwrap(host.stage), places)
    }

    private func pull(_ stage: DesktopStage, _ draws: () -> Void = {}) {
        stage.hold(true, pulled: true)
        draws()
        stage.hold(false, pulled: true)
    }

    private func pause() { RunLoop.main.run(until: Date() + 0.4) }

    func testAWindowSizedByTheSystemPastItsLimitsComesBackAfterAPause() throws {
        let (_, host, _, places) = try film(most: 640, ratio: Self.wide)
        for width in [500, 700, 900] as [Float] { draw(host, width, 800) }
        XCTAssertEqual(places.frames, [])
        pause()
        XCTAssertEqual(places.frames, [CGRect(x: 40, y: 30, width: 640, height: 360)])
        XCTAssertEqual(places.ends, 1)
    }

    func testAPulledWindowKeepsItsSizeInAPauseAndComesBackOnceWhenTheUserLetsGo() throws {
        var tell: ((Bool, Bool) -> Void)?
        Desktop.onHold = { tell = $0 }
        Desktop.followWindows()
        let (window, host, stage, places) = try film(ratio: Self.wide)
        draw(host, 500, 200)
        host.perform { tell?(true, true) }
        for width in [500, 640] as [Float] {
            draw(host, width, 200)
            pause()
        }
        XCTAssertTrue(window.inLiveResize)
        XCTAssertEqual(places.frames, [])
        XCTAssertEqual(places.ends, 0)
        host.perform { tell?(false, true) }
        pause()
        XCTAssertFalse(window.inLiveResize)
        XCTAssertEqual(places.frames, [CGRect(x: 40, y: 30, width: 640, height: 360)])
        XCTAssertEqual(places.ends, 1)
        pull(stage) { draw(host, 640, 300) }
        draw(host, 800, 300)
        pause()
        XCTAssertEqual([places.frames.count, places.ends], [2, 2])
        XCTAssertEqual(places.frames.last?.size, CGSize(width: 800, height: 450), "the last size is drawn after the release")
        stage.hold(true, pulled: true)
        draw(host, 700, 300)
        window.orderOut(nil)
        window.orderFront(nil)
        XCTAssertFalse(window.inLiveResize)
    }

    func testAPullThatEndsBeforeItsFirstFrameCounts() throws {
        let (_, host, stage, places) = try film(ratio: Self.wide), size = CGSize(width: 640, height: 360)
        pull(stage)
        draw(host, 640, 180)
        pause()
        XCTAssertEqual(places.frames.map(\.size), [size])
        for height in [360, 720] as [Float] {
            pull(stage)
            pause()
            draw(host, 640, height)
            pause()
        }
        XCTAssertEqual(places.frames.map(\.size), [size, size], "a press that pulled nothing is over after a pause")
    }

    func testTheBarThatLoomDrawsIsAPartOfTheSize() throws {
        DesktopStage.frameInset = { _, _ in 36 }
        let (_, host, stage, places) = try film(least: CGSize(width: 320, height: 180), most: 500)
        for (height, asked) in [(200, []), (180, []), (500, []), (510, [500]), (170, [180])] as [(Float, [CGFloat])] {
            places.frames = []
            pull(stage) { draw(host, 400, height) }
            pause()
            XCTAssertEqual(places.frames.map(\.height), asked, "\(height)")
        }
    }

    func testAnOrdinaryWindowKeepsEverySizeOfTheSystem() throws {
        for bar in [0, 36] as [Float] {
            DesktopStage.frameInset = { _, _ in bar }
            let (window, host, stage, places) = try film(least: CGSize(width: 300, height: 170))
            for (width, height) in [(320, 200), (300, 170), (200, 100), (900, 90)] as [(Float, Float)] {
                draw(host, width, height)
                XCTAssertTrue(window.inLiveResize)
                pause()
                XCTAssertFalse(window.inLiveResize)
                pull(stage) { draw(host, width + 1, height) }
                XCTAssertEqual(window.frame.size, CGSize(width: CGFloat(width + 1), height: CGFloat(height - bar)))
            }
            XCTAssertEqual(places.frames, [])
        }
    }

    func testAWindowThatTheSystemPutsOnHalfOfTheScreenStaysOnIt() throws {
        for snapsWhileCarried in [false, true] {
            let (_, host, stage, places) = try film(most: 1920, ratio: Self.wide)
            stage.hold(true, pulled: false)
            if !snapsWhileCarried { stage.hold(false, pulled: false) }
            host.stands(at: CGPoint(x: 960, y: 0))
            draw(host, 960, 1040)
            if snapsWhileCarried { stage.hold(false, pulled: false) }
            pause()
            XCTAssertEqual(places.frames, [CGRect(x: 960, y: 0, width: 960, height: 540)])
        }
    }

    func testTheFirstPullStartsFromTheSizeThatTheSystemGave() throws {
        let window = try window(), places = Places()
        window.limits.aspectRatio = Self.wide
        window.orderFront(nil)
        let host = try XCTUnwrap(presenter.host(of: window))
        draw(host, 640, 180)
        LoomPresentedWindow.presenter = places
        pull(try XCTUnwrap(host.stage)) { draw(host, 640, 270) }
        pause()
        XCTAssertEqual(places.frames.map(\.size), [CGSize(width: 480, height: 270)])
    }

    func testEveryLimitReachesTheHost() throws {
        var told: [(UInt32, LoomWindowLimits)] = [], limits = LoomWindowLimits()
        Desktop.limit = { told.append(($0, $1)) }
        XCTAssertEqual([limits.hosted.most_width, limits.hosted.most_height], [.infinity, .infinity])
        (limits.minimum, limits.maximum, limits.aspectRatio) = (CGSize(width: 1, height: 2), CGSize(width: 3, height: 4), CGSize(width: 5, height: 6))
        let hosted = limits.hosted
        XCTAssertEqual([hosted.least_width, hosted.least_height, hosted.most_width, hosted.most_height, hosted.ratio_width, hosted.ratio_height], [1, 2, 3, 4, 5, 6])
        let window = try window()
        window.minSize = CGSize(width: 1, height: 2)
        window.orderFront(nil)
        for _ in 0 ..< 2 { window.limits = limits }
        presenter.end()
        main.limits = limits
        presenter.start(with: try DesktopStage(main, title: "Main"))
        Desktop.main.start(at: nil, minimumSize: CGSize(width: 2, height: 2))
        let id = told[0].0
        XCTAssertEqual(told.map(\.0), [id, id, 0, 0])
        XCTAssertNotEqual(id, 0)
        var only = LoomWindowLimits(), changed = limits
        (only.minimum, changed.minimum) = (limits.minimum, CGSize(width: 2, height: 2))
        XCTAssertEqual(told.map(\.1), [only, limits, limits, changed])
    }

    func testMovesAndSizesAreHeardOnce() throws {
        let (window, host, _, _) = try film()
        var frames: [CGRect] = []
        host.moved(to: WindowPlace(frame: window.frame))
        window.onFrameChange = { [weak window] in window.map { frames.append($0.frame) } }
        let byTheApp = CGRect(x: 90, y: 70, width: 320, height: 180), byTheUser = CGRect(x: 60, y: 50, width: 320, height: 180)
        window.setFrame(byTheApp, display: true)
        for frame in [byTheApp, byTheUser] {
            host.stands(at: frame.origin)
            host.moved(to: WindowPlace(frame: frame))
        }
        draw(host, 400, 180)
        XCTAssertEqual(frames, [byTheApp, byTheUser, CGRect(x: 60, y: 50, width: 400, height: 180)])
    }

    func testAWindowOpensOnTopAndTheMainWindowCanBeRaisedAndDragged() throws {
        var asked: [String] = []
        Desktop.stayOnTop = { asked.append("\($0) top \($1)") }
        Desktop.drag = { asked.append("\(Desktop.window.id) drag") }
        let window = try window()
        window.staysOnTop = true
        window.orderFront(nil)
        main.staysOnTop = true
        main.drag()
        XCTAssertEqual(asked, ["\(try XCTUnwrap(presenter.host(of: window)).id) top true", "0 top true", "0 drag"])
    }

    func testAWindowWithoutABorderDrawsOnItsOwnAndLeavesWithTheMainOne() throws {
        let focused = try film { $0.isBorderless = true }.1, full = try film { $0.isBorderless = true; $0.toggleFullScreen(nil) }.1
        let (window, host, _, _) = try film { ($0.isBorderless, $0._canBecomeKey) = (true, false) }
        XCTAssertEqual([focused, host].map { $0.screen?.paintsBackground }, [false, false])
        XCTAssertEqual([Desktop.main, focused, host, full].map(\.movesByBackground), [false, true, true, false])
        LoomPresentedWindow.presenter = presenter
        Desktop.main.wasClosed?()
        XCTAssertFalse(window.isVisible)
        XCTAssertNil(presenter.host(of: window))
    }

    private final class Video: LoomHostView {
        override var mouseDownCanMoveWindow: Bool { true }
        override var isOpaque: Bool { true }
    }

    func testAVideoIsCarriedByItsPictureAndItsButtonKeepsThePress() throws {
        var calls: [String] = []
        Desktop.drag = { calls.append("drag") }
        Desktop.move = { calls.append("move \($0) \(Desktop.screen?.pressedChild == nil)") }
        let monitor = LoomView.input.monitor([.primaryDown, .primaryUp]) {
            calls.append($0.eventKind == .primaryDown ? "down" : "up")
            return false
        }
        defer { monitor.cancel() }
        for isBorderless in [true, false] {
            let content = try window(#"ZStack { Button("Play") { emit("play") }.frame(width: 60, height: 40) }.fillWidth().fillHeight()"#) { calls.append("play") }.root.subviews[0]
            let (_, host, _, _) = try film {
                $0.isBorderless = isBorderless
                let video = Video(frame: $0.root.bounds)
                content.frame = video.bounds
                video.addSubview(content)
                $0.fill(with: video)
            }
            host.movesByBackground = true
            func heard(_ kind: UInt32, _ x: Float, _ y: Float, clicks: UInt32 = 1) -> [String] {
                calls = []
                host.perform { mouse(kind, x, y, 0, clicks, 0) }
                return calls
            }
            XCTAssertEqual(heard(1, 160, 90) + heard(2, 160, 90), ["down", "up", "play"])
            for clicks in [1, 2] as [UInt32] {
                XCTAssertEqual(heard(1, 20, 20, clicks: clicks), ["down", isBorderless ? "drag" : "move \(clicks) true"])
                XCTAssertEqual(host.screen?.pressedChild != nil, isBorderless)
                XCTAssertEqual(heard(2, 20, 20, clicks: clicks), ["up"])
                XCTAssertNil(host.screen?.pressedChild)
            }
        }
    }
}
